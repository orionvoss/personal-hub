//! HTTP routes for Probe module:
//! - Owner management APIs (/probe/api/*) reuse main Personal Hub owner session + CSRF checks.
//! - Agent endpoints (/probe/agent/*) use independent per-server credentials scoped strictly
//!   to that server_id and never access other servers or Personal Hub business data.

use super::{
    billing::{BillingCycle, parse_price_scaled, validate_currency},
    ingest::ingest_report_items_in_tx,
    ip_quality::{IpRefreshScope, is_valid_key_provider},
    queries,
    runtime::{ProbeState, empty_report_item, expire_stale_tasks},
    secrets::mask_key_hint,
    storage::prune_history_older_than,
};
use crate::core::{
    dates,
    http::{ApiError, Reply},
    identity::{self, Credential},
};
use axum::{
    Json, Router,
    extract::{
        DefaultBodyLimit, Path, Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::{HeaderMap, StatusCode, header::AUTHORIZATION},
    routing::{delete, get, post, put},
};
use chrono_tz::Tz;
use probe_core::{
    AGENT_VERSION, AgentConfig, MAX_REPORT_BATCH_ITEMS, MAX_REPORT_BODY_BYTES, PendingTask,
    RegisterRequest, RegisterResponse, ReportBatch, SpeedtestPreset, TaskState, TaskType,
    TaskUpdate, TasksPollResponse, net_quality::is_valid_target_id, random_hex,
    services::find_service, unix_now_secs, valid_probe_id,
};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    sync::{Arc, OnceLock},
    time::Duration,
};
use subtle::ConstantTimeEq;

const ENROLL_TTL_SECS: i64 = 86_400; // 24h one-time enrollment token
const MAX_LONG_POLL_SECS: u64 = 25;

pub(crate) fn routes(probe: Arc<ProbeState>) -> Router<Arc<crate::core::storage::Database>> {
    let owner_api = Router::new()
        .route("/probe/api/overview", get(overview_handler))
        .route("/probe/api/servers", post(create_server_handler))
        .route(
            "/probe/api/servers/{id}",
            get(server_detail_handler)
                .put(update_server_handler)
                .delete(delete_server_handler),
        )
        .route(
            "/probe/api/servers/{id}/metrics",
            get(server_metrics_handler),
        )
        .route(
            "/probe/api/servers/{id}/net-quality",
            get(server_net_quality_handler),
        )
        .route(
            "/probe/api/servers/{id}/enrollment",
            post(regen_enrollment_handler),
        )
        .route("/probe/api/servers/{id}/revoke", post(revoke_agent_handler))
        .route("/probe/api/servers/{id}/tasks", post(trigger_task_handler))
        .route(
            "/probe/api/servers/{id}/tasks/{task_id}/cancel",
            post(cancel_task_handler),
        )
        .route(
            "/probe/api/servers/{id}/ip-quality/refresh",
            post(refresh_ip_quality_handler),
        )
        .route("/probe/api/compare", get(compare_handler))
        .route(
            "/probe/api/servers/{id}/tasks/{task_id}",
            get(task_status_handler),
        )
        .route("/probe/api/servers/{id}/ip-quality", get(ip_status_handler))
        .route(
            "/probe/api/settings",
            get(get_settings_handler).put(put_settings_handler),
        )
        .route("/probe/api/api-keys", put(put_api_key_handler))
        .route(
            "/probe/api/api-keys/{provider}",
            delete(delete_api_key_handler),
        )
        .route("/probe/api/maintenance/prune", post(prune_handler))
        .layer(DefaultBodyLimit::max(64 * 1024));

    let agent_api = Router::new()
        .route("/probe/agent/register", post(agent_register_handler))
        .route("/probe/agent/report", post(agent_report_handler))
        .route("/probe/agent/tasks", get(agent_tasks_handler))
        .layer(DefaultBodyLimit::max(MAX_REPORT_BODY_BYTES));

    owner_api.merge(agent_api).with_state(probe)
}

/// Authenticate owner browser/program session against the main Personal Hub database.
async fn verify_owner(probe: &ProbeState, headers: &HeaderMap) -> Result<(), ApiError> {
    let credential = Credential::from_headers(headers)?;
    identity::authorized_read(Arc::clone(&probe.main_db), credential, |_, device| {
        if !device.sync_scope.is_all() {
            return Err(ApiError::conflict("sync_scope_mismatch"));
        }
        Ok(())
    })
    .await
}

/// Authenticate owner and load hub time zone in a single deferred SQLite snapshot.
async fn verify_owner_with_tz(probe: &ProbeState, headers: &HeaderMap) -> Result<Tz, ApiError> {
    let credential = Credential::from_headers(headers)?;
    identity::authorized_read(Arc::clone(&probe.main_db), credential, |tx, device| {
        if !device.sync_scope.is_all() {
            return Err(ApiError::conflict("sync_scope_mismatch"));
        }
        Ok(dates::hub_zone(tx).unwrap_or(chrono_tz::Asia::Hong_Kong))
    })
    .await
}

fn sha256_bytes(value: &str) -> [u8; 32] {
    Sha256::digest(value.as_bytes()).into()
}

fn extract_agent_bearer(headers: &HeaderMap) -> Result<String, ApiError> {
    let mut vals = headers.get_all(AUTHORIZATION).iter();
    let Some(header) = vals.next() else {
        return Err(ApiError::unauthorized());
    };
    if vals.next().is_some() {
        return Err(ApiError::unauthorized());
    }
    let text = header.to_str().map_err(|_| ApiError::unauthorized())?;
    let (scheme, token) = text.split_once(' ').ok_or_else(ApiError::unauthorized)?;
    if !scheme.eq_ignore_ascii_case("Bearer") || !token.starts_with("phubp.") {
        return Err(ApiError::unauthorized());
    }
    Ok(token.to_owned())
}

async fn authenticate_agent(probe: &ProbeState, headers: &HeaderMap) -> Result<String, ApiError> {
    let token = extract_agent_bearer(headers)?;
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 || !valid_probe_id(parts[1]) || parts[2].len() != 64 {
        return Err(ApiError::unauthorized());
    }
    let server_id = parts[1].to_owned();
    let token_hash = sha256_bytes(&token);
    let sid = server_id.clone();
    let probe_db = probe.require_db()?;

    let allowed = probe_db
        .call("authenticate probe agent", move |conn| {
            let row: Option<(Option<Vec<u8>>, i64, i64)> = conn
                .query_row(
                    "SELECT device_token_hash, revoked, enabled FROM servers WHERE id=?1 AND is_local=0",
                    [&sid],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let Some((Some(expected), revoked, enabled)) = row else {
                return Ok(false);
            };
            if revoked != 0 || enabled == 0 || expected.len() != 32 {
                return Ok(false);
            }
            Ok(bool::from(expected.as_slice().ct_eq(&token_hash)))
        })
        .await
        .map_err(|_| ApiError::internal())?;
    if !allowed {
        return Err(ApiError::unauthorized());
    }
    Ok(server_id)
}

fn trusted_origin(raw: &str) -> Option<String> {
    let host_port = raw.strip_prefix("https://")?;
    let authority = host_port.strip_suffix('/').unwrap_or(host_port);
    if authority.contains(['/', '@', '\\'])
        || raw.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }
    let u = reqwest::Url::parse(raw).ok()?;
    if u.scheme() != "https"
        || !u.username().is_empty()
        || u.password().is_some()
        || u.query().is_some()
        || u.fragment().is_some()
        || u.path() != "/"
    {
        return None;
    }
    let host = u.host_str()?.trim_matches(['[', ']']).trim_end_matches('.');
    match host.parse::<std::net::IpAddr>() {
        Ok(ip) if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() => return None,
        Ok(std::net::IpAddr::V4(ip)) if ip.is_private() || ip.is_link_local() => return None,
        Ok(std::net::IpAddr::V6(ip))
            if ip.to_ipv4_mapped().is_some()
                || ip.is_unicast_link_local()
                || ip.is_unique_local() =>
        {
            return None;
        }
        Err(_)
            if !host.contains('.')
                || host.ends_with(".localhost")
                || !host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-') =>
        {
            return None;
        }
        _ => {}
    }
    Some(u.origin().ascii_serialization())
}

#[test]
fn only_configured_public_https_origins_are_accepted() {
    for invalid in [
        "http://public.example",
        "https://127.0.0.1",
        "https://localhost",
        "https://[::1]",
        "https://[::ffff:127.0.0.1]",
        "https://user@hub.example",
        "https://@hub.example",
        "https://hub.example/..",
        "https://hub.example/#frag",
        "https://hub.example/path",
        "https://hub.example?x=1",
        "https://bad'host.example",
    ] {
        assert!(trusted_origin(invalid).is_none());
    }
    assert_eq!(
        trusted_origin("https://hub.example:443/").as_deref(),
        Some("https://hub.example")
    );
}

pub(crate) fn agent_origin() -> Option<String> {
    static CACHED: OnceLock<Option<String>> = OnceLock::new();
    CACHED
        .get_or_init(|| {
            trusted_origin(&std::env::var("PERSONAL_HUB_AGENT_ORIGIN").ok()?)
                .filter(|o| Some(o) != std::env::var("PERSONAL_HUB_PUBLIC_ORIGIN").ok().as_ref())
        })
        .clone()
}

const INSTALL_TTL: i64 = 600;

fn enrollment(id: &str, now: i64) -> Result<(serde_json::Value, Vec<u8>, Vec<u8>), ApiError> {
    let manual = format!(
        "phubr_{}",
        random_hex(24).map_err(|_| ApiError::internal())?
    );
    let short = format!(
        "phubi_{}",
        random_hex(32).map_err(|_| ApiError::internal())?
    );
    let command = agent_origin().map(|origin| {
        include_str!("../../../scripts/bootstrap-agent.sh")
            .replace("@ORIGIN@", &origin)
            .replace("@SERVER@", id)
            .replace("@INSTALL@", &short)
    });
    let body = json!({"id":id, "install_command":command, "install_expires_at":now+INSTALL_TTL,
        "enrollment_token":manual, "enrollment_expires_at":now+ENROLL_TTL_SECS});
    Ok((
        body,
        sha256_bytes(&manual).to_vec(),
        sha256_bytes(&short).to_vec(),
    ))
}

// ── Owner Endpoints ──────────────────────────────────────────────────────────

async fn overview_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
) -> Result<Reply, ApiError> {
    let tz = verify_owner_with_tz(&probe, &headers).await?;
    let probe_db = probe.require_db()?;
    let offline_timeout = probe.cached_config().offline_timeout_secs;
    let body = queries::get_overview(&probe_db, tz, offline_timeout, probe.health_json())
        .await
        .map_err(|_| ApiError::internal())?;
    Ok(Reply::ok(body))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BillingInput {
    #[serde(default, deserialize_with = "nullable")]
    price: Option<Option<String>>,
    currency: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    cycle: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    expires_at: Option<Option<String>>,
}

// A missing key leaves the old value intact. An explicit null clears it.
fn nullable<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateServerRequest {
    #[serde(default)]
    id: Option<String>,
    name: String,
    #[serde(default)]
    region_code: Option<String>,
    #[serde(default)]
    region_label: Option<String>,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default)]
    sort_order: Option<i64>,
    #[serde(default)]
    traffic_quota_gb: Option<f64>,
    #[serde(default)]
    traffic_reset_day: Option<u32>,
    #[serde(default)]
    traffic_mode: Option<String>,
    #[serde(default)]
    billing: Option<BillingInput>,
}

fn validate_optional_date(raw: Option<&str>) -> Result<Option<String>, ApiError> {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .map_err(|_| ApiError::bad_request("invalid_date"))?;
    Ok(Some(s.to_owned()))
}

#[derive(Default)]
struct ParsedBilling {
    price: Option<i64>,
    currency: Option<String>,
    cycle: Option<String>,
    expires_at: Option<String>,
}

fn parse_billing_fields(b: Option<&BillingInput>) -> Result<ParsedBilling, ApiError> {
    let Some(b) = b else {
        return Ok(ParsedBilling::default());
    };
    let price = b
        .price
        .as_ref()
        .and_then(|s| s.as_deref())
        .filter(|s| !s.trim().is_empty())
        .map(parse_price_scaled)
        .transpose()
        .map_err(ApiError::bad_request)?;
    let currency = b
        .currency
        .as_deref()
        .map(validate_currency)
        .transpose()
        .map_err(ApiError::bad_request)?;
    let cycle = b
        .cycle
        .as_ref()
        .and_then(|s| s.as_deref())
        .filter(|s| !s.is_empty())
        .map(|s| {
            BillingCycle::from_str(s)
                .map(|v| v.as_str().to_owned())
                .ok_or_else(|| ApiError::bad_request("invalid_billing_cycle"))
        })
        .transpose()?;
    let expires_at = validate_optional_date(b.expires_at.as_ref().and_then(|s| s.as_deref()))?;
    Ok(ParsedBilling {
        price,
        currency,
        cycle,
        expires_at,
    })
}

fn checked_notes(notes: Option<String>) -> Result<Option<String>, ApiError> {
    if notes.as_ref().is_some_and(|s| s.chars().count() > 1502) {
        return Err(ApiError::bad_request("notes_too_long"));
    }
    Ok(notes)
}

fn clean_text(raw: Option<String>, max_chars: usize) -> String {
    raw.unwrap_or_default()
        .trim()
        .chars()
        .take(max_chars)
        .collect()
}

fn parse_quota_bytes(gb: Option<f64>) -> Result<Option<i64>, ApiError> {
    match gb {
        None => Ok(None),
        Some(v) if v <= 0.0 => Ok(None),
        Some(v) if v.is_finite() && v <= 1_000_000.0 => {
            Ok(Some((v * 1024.0 * 1024.0 * 1024.0).round() as i64))
        }
        _ => Err(ApiError::bad_request("invalid_traffic_quota")),
    }
}

fn parse_traffic_mode(raw: Option<String>) -> Result<String, ApiError> {
    let mode = raw.unwrap_or_else(|| "both".to_owned());
    match mode.as_str() {
        "outbound" | "inbound" | "both" => Ok(mode),
        _ => Err(ApiError::bad_request("invalid_traffic_mode")),
    }
}

async fn create_server_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    body: Result<Json<CreateServerRequest>, JsonRejection>,
) -> Result<Reply, ApiError> {
    verify_owner(&probe, &headers).await?;
    let Json(input) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
    let name = input.name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 64 {
        return Err(ApiError::bad_request("invalid_server_name"));
    }
    let id = match input.id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(custom) => {
            if !valid_probe_id(custom) || custom == "local-hub" {
                return Err(ApiError::bad_request("invalid_server_id"));
            }
            custom.to_owned()
        }
        None => format!("vps-{}", random_hex(6).map_err(|_| ApiError::internal())?),
    };
    let region_code = clean_text(input.region_code, 8).to_ascii_uppercase();
    let region_label = clean_text(input.region_label, 32);
    let notes = checked_notes(input.notes)?;
    let sort_order = input.sort_order.unwrap_or(0).clamp(-9999, 9999);
    let quota_bytes = parse_quota_bytes(input.traffic_quota_gb)?;
    let reset_day = input.traffic_reset_day.unwrap_or(1).clamp(1, 31) as i64;
    let traffic_mode = parse_traffic_mode(input.traffic_mode)?;
    let billing = parse_billing_fields(input.billing.as_ref())?;

    let now = unix_now_secs();
    let (body, enroll_hash, install_hash) = enrollment(&id, now)?;
    let expires = now + ENROLL_TTL_SECS;

    let sid = id.clone();
    let probe_db = probe.require_db()?;
    probe_db
        .call("create probe server", move |conn| {
            conn.execute(
                "INSERT INTO servers(
                    id,name,region_code,region_label,notes,sort_order,enrollment_token_hash,enrollment_expires_at,
                    install_hash,install_expires_at,traffic_quota_bytes,traffic_reset_day,traffic_mode,
                    renewal_price_scaled,currency,billing_cycle,expires_at,created_at,updated_at
                ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?18)",
                params![sid,name,region_code,region_label,notes.unwrap_or_default(),sort_order,
                    enroll_hash,expires,install_hash,now+INSTALL_TTL,quota_bytes,reset_day,traffic_mode,
                    billing.price,billing.currency.as_deref().unwrap_or("USD"),billing.cycle,billing.expires_at,now],
            )
        })
        .await
        .map_err(|e| {
            if e.contains("UNIQUE") {
                ApiError::conflict("server_already_exists")
            } else {
                ApiError::internal()
            }
        })?;

    Ok(Reply {
        status: StatusCode::CREATED,
        body,
    })
}

async fn server_detail_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Reply, ApiError> {
    let tz = verify_owner_with_tz(&probe, &headers).await?;
    if !valid_probe_id(&id) {
        return Err(ApiError::bad_request("invalid_server_id"));
    }
    let probe_db = probe.require_db()?;
    let offline_timeout = probe.cached_config().offline_timeout_secs;
    let body = queries::get_server_detail(&probe_db, &id, tz, offline_timeout)
        .await
        .map_err(|_| ApiError::internal())?
        .ok_or_else(|| ApiError::not_found("server_not_found"))?;
    Ok(Reply::ok(body))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateServerRequest {
    name: String,
    #[serde(default)]
    region_code: Option<String>,
    #[serde(default)]
    region_label: Option<String>,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default)]
    sort_order: Option<i64>,
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default, deserialize_with = "nullable")]
    traffic_quota_gb: Option<Option<f64>>,
    #[serde(default)]
    traffic_reset_day: Option<u32>,
    #[serde(default)]
    traffic_mode: Option<String>,
    #[serde(default)]
    billing: Option<BillingInput>,
}

async fn update_server_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Result<Json<UpdateServerRequest>, JsonRejection>,
) -> Result<Reply, ApiError> {
    verify_owner(&probe, &headers).await?;
    if !valid_probe_id(&id) {
        return Err(ApiError::bad_request("invalid_server_id"));
    }
    let Json(input) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
    let name = input.name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 64 {
        return Err(ApiError::bad_request("invalid_server_name"));
    }
    let region_code = input
        .region_code
        .map(|s| clean_text(Some(s), 8).to_ascii_uppercase());
    let region_label = input.region_label.map(|s| clean_text(Some(s), 32));
    let notes = checked_notes(input.notes)?;
    let sort_order = input.sort_order.map(|v| v.clamp(-9999, 9999));
    let quota_bytes = parse_quota_bytes(input.traffic_quota_gb.flatten())?;
    let reset_day = input.traffic_reset_day.map(|v| v.clamp(1, 31));
    let traffic_mode = input
        .traffic_mode
        .map(|v| parse_traffic_mode(Some(v)))
        .transpose()?;
    let billing = parse_billing_fields(input.billing.as_ref())?;
    let now = unix_now_secs();
    let sid = id.clone();
    let probe_db = probe.require_db()?;

    let updated = probe_db
        .call("update probe server", move |conn| {
            conn.execute(
                "UPDATE servers SET
                    name=?2, region_code=COALESCE(?3,region_code), region_label=COALESCE(?4,region_label),
                    notes=COALESCE(?5,notes), sort_order=COALESCE(?6,sort_order), enabled=COALESCE(?7,enabled),
                    traffic_quota_bytes=CASE WHEN ?8 THEN ?9 ELSE traffic_quota_bytes END,
                    traffic_reset_day=COALESCE(?10,traffic_reset_day),traffic_mode=COALESCE(?11,traffic_mode),
                    renewal_price_scaled=CASE WHEN ?12 THEN ?13 ELSE renewal_price_scaled END,
                    currency=COALESCE(?14,currency),billing_cycle=CASE WHEN ?15 THEN ?16 ELSE billing_cycle END,
                    expires_at=CASE WHEN ?17 THEN ?18 ELSE expires_at END,updated_at=?19 WHERE id=?1",
                params![sid,name,region_code,region_label,notes,sort_order,input.enabled,input.traffic_quota_gb.is_some(),
                        quota_bytes,reset_day,traffic_mode,
                        input.billing.as_ref().is_some_and(|b|b.price.is_some()),billing.price,billing.currency,
                        input.billing.as_ref().is_some_and(|b|b.cycle.is_some()),billing.cycle,
                        input.billing.as_ref().is_some_and(|b|b.expires_at.is_some()),billing.expires_at,now],
            )
        })
        .await
        .map_err(|_| ApiError::internal())?;
    if updated == 0 {
        return Err(ApiError::not_found("server_not_found"));
    }
    Ok(Reply::ok(json!({ "updated": true, "id": id })))
}

async fn delete_server_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Reply, ApiError> {
    verify_owner(&probe, &headers).await?;
    if !valid_probe_id(&id) {
        return Err(ApiError::bad_request("invalid_server_id"));
    }
    if id == "local-hub" {
        return Err(ApiError::bad_request("cannot_delete_local_server"));
    }
    let sid = id.clone();
    let probe_db = probe.require_db()?;
    let deleted = probe_db
        .call("delete probe server", move |conn| {
            conn.execute("DELETE FROM servers WHERE id=?1 AND is_local=0", [&sid])
        })
        .await
        .map_err(|_| ApiError::internal())?;
    if deleted == 0 {
        return Err(ApiError::not_found("server_not_found"));
    }
    probe.clear_server_cache(&id);
    Ok(Reply::ok(json!({ "deleted": true, "id": id })))
}

async fn regen_enrollment_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Reply, ApiError> {
    verify_owner(&probe, &headers).await?;
    if !valid_probe_id(&id) || id == "local-hub" {
        return Err(ApiError::bad_request("invalid_server_id"));
    }
    let now = unix_now_secs();
    let (body, enroll_hash, install_hash) = enrollment(&id, now)?;
    let expires = now + ENROLL_TTL_SECS;
    let sid = id.clone();
    let probe_db = probe.require_db()?;
    let updated = probe_db
        .call("regenerate enrollment token", move |conn| {
            conn.execute(
                "UPDATE servers SET enrollment_token_hash=?2, enrollment_expires_at=?3, revoked=0, updated_at=?4, install_hash=?5, install_expires_at=?6 WHERE id=?1 AND is_local=0 AND device_token_hash IS NULL",
                params![&sid, enroll_hash, expires, now,install_hash,now+INSTALL_TTL],
            )
        })
        .await
        .map_err(|_| ApiError::internal())?;
    if updated == 0 {
        return Err(ApiError::conflict("already_registered"));
    }
    Ok(Reply::ok(body))
}

async fn revoke_agent_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Reply, ApiError> {
    verify_owner(&probe, &headers).await?;
    if !valid_probe_id(&id) || id == "local-hub" {
        return Err(ApiError::bad_request("invalid_server_id"));
    }
    let now = unix_now_secs();
    let sid = id.clone();
    let probe_db = probe.require_db()?;
    let updated = probe_db
        .call("revoke agent credential", move |conn| {
            conn.execute(
                "UPDATE servers SET revoked=1, device_token_hash=NULL, install_hash=NULL, install_expires_at=NULL, enrollment_token_hash=NULL, enrollment_expires_at=NULL, updated_at=?2 WHERE id=?1 AND is_local=0",
                params![&sid, now],
            )
        })
        .await
        .map_err(|_| ApiError::internal())?;
    if updated == 0 {
        return Err(ApiError::not_found("server_not_found"));
    }
    probe.clear_server_cache(&id);
    Ok(Reply::ok(json!({ "revoked": true, "id": id })))
}

#[derive(Deserialize)]
struct RangeQuery {
    #[serde(default)]
    range: Option<String>,
}

async fn server_metrics_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    q: Result<Query<RangeQuery>, QueryRejection>,
) -> Result<Reply, ApiError> {
    verify_owner(&probe, &headers).await?;
    if !valid_probe_id(&id) {
        return Err(ApiError::bad_request("invalid_server_id"));
    }
    let Query(q) = q.map_err(|_| ApiError::bad_request("invalid_query"))?;
    let range = q.range.as_deref().unwrap_or("24h");
    if !matches!(range, "24h" | "7d" | "30d") {
        return Err(ApiError::bad_request("invalid_range"));
    }
    let probe_db = probe.require_db()?;
    let body = queries::get_metrics_series(&probe_db, &id, range)
        .await
        .map_err(|_| ApiError::internal())?;
    Ok(Reply::ok(body))
}

async fn server_net_quality_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    q: Result<Query<RangeQuery>, QueryRejection>,
) -> Result<Reply, ApiError> {
    let tz = verify_owner_with_tz(&probe, &headers).await?;
    if !valid_probe_id(&id) {
        return Err(ApiError::bad_request("invalid_server_id"));
    }
    let Query(q) = q.map_err(|_| ApiError::bad_request("invalid_query"))?;
    let range = q.range.as_deref().unwrap_or("24h");
    if !matches!(range, "24h" | "7d" | "30d") {
        return Err(ApiError::bad_request("invalid_range"));
    }
    let probe_db = probe.require_db()?;
    let body = queries::get_net_quality(&probe_db, &id, range, tz)
        .await
        .map_err(|_| ApiError::internal())?;
    Ok(Reply::ok(body))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TriggerTaskRequest {
    task: String, // collect_metrics | net_quality | service_check | public_ip | speedtest
    #[serde(default)]
    service_id: Option<String>,
    #[serde(default)]
    ip_version: Option<u8>,
    #[serde(default)]
    preset: Option<String>,
    #[serde(default)]
    confirm_traffic: bool,
}

async fn trigger_task_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Result<Json<TriggerTaskRequest>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let tz = verify_owner_with_tz(&probe, &headers).await?;
    if !valid_probe_id(&id) {
        return Err(ApiError::bad_request("invalid_server_id"));
    }
    let Json(input) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
    let task_type = match input.task.as_str() {
        "collect_metrics" => TaskType::CollectMetrics,
        "net_quality" => TaskType::NetQuality,
        "public_ip" => TaskType::PublicIp,
        "service_check" => {
            if let Some(ref sid) = input.service_id
                && find_service(sid).is_none()
            {
                return Err(ApiError::bad_request("unknown_service_id"));
            }
            if let Some(v) = input.ip_version
                && v != 4
                && v != 6
            {
                return Err(ApiError::bad_request("invalid_ip_version"));
            }
            TaskType::ServiceCheck {
                service_id: input.service_id,
                ip_version: input.ip_version,
            }
        }
        "speedtest" => {
            if !input.confirm_traffic {
                return Err(ApiError::bad_request("speedtest_confirmation_required"));
            }
            let preset = match input.preset.as_deref().unwrap_or("small") {
                "small" => SpeedtestPreset::Small,
                "medium" => SpeedtestPreset::Medium,
                _ => return Err(ApiError::bad_request("invalid_speedtest_preset")),
            };
            TaskType::Speedtest { preset }
        }
        _ => return Err(ApiError::bad_request("unknown_task_type")),
    };

    let probe_db = probe.require_db()?;
    let task_id = format!("t-{}", random_hex(8).map_err(|_| ApiError::internal())?);
    let now = unix_now_secs();
    let task_json = serde_json::to_string(&task_type).map_err(|_| ApiError::internal())?;

    // Local resource collection completes synchronously inside the POST so the UI updates immediately.
    if id == "local-hub" && matches!(task_type, TaskType::CollectMetrics) {
        let cfg = probe.cached_config();
        let metrics = probe
            .sample_local_metrics(cfg.nic_filter.as_deref(), true, true)
            .await;
        let mut item = empty_report_item(&probe.local_boot_id(), unix_now_secs());
        item.static_info = probe.take_local_static_info();
        item.metrics = Some(metrics);
        item.task_update = Some(TaskUpdate {
            task_id: task_id.clone(),
            state: TaskState::Completed,
            message: None,
        });
        let tid = task_id.clone();
        let tj = task_json;
        let outcome = probe_db
            .call("collect local metrics synchronously", move |conn| {
                let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM servers WHERE id='local-hub')",
                    [],
                    |r| r.get(0),
                )?;
                if !exists {
                    return Ok(None);
                }
                tx.execute(
                    "INSERT INTO probe_tasks(task_id, server_id, task_json, state, created_at, updated_at)
                     VALUES(?1, 'local-hub', ?2, 'running', ?3, ?3)",
                    params![&tid, &tj, now],
                )?;
                let items = [item];
                let out = ingest_report_items_in_tx(
                    &tx,
                    "local-hub",
                    AGENT_VERSION,
                    &items,
                    tz,
                    Some(&cfg),
                    None,
                )?;
                tx.commit()?;
                Ok(Some(out))
            })
            .await
            .map_err(|_| ApiError::internal())?
            .ok_or_else(|| ApiError::not_found("server_not_found"))?;
        probe.notify_task(&task_id);
        return Ok(Reply::ok(json!({
            "task_id": task_id,
            "server_id": id,
            "state": "completed",
            "result": outcome.last_task_result,
        })));
    }

    let sid = id.clone();
    let is_speedtest = matches!(task_type, TaskType::Speedtest { .. });
    let tid = task_id.clone();

    let enqueue_res = probe_db
        .call("enqueue probe task atomically", move |conn| {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let _ = expire_stale_tasks(&tx, now)?;
            let is_local: Option<bool> = tx
                .query_row("SELECT is_local!=0 FROM servers WHERE id=?1", [&sid], |r| {
                    r.get(0)
                })
                .optional()?;
            let Some(is_local) = is_local else {
                return Ok(Err("not_found"));
            };
            if is_speedtest {
                let active_count: i64 = tx.query_row(
                    "SELECT COUNT(*) FROM probe_tasks
                     WHERE server_id=?1 AND state IN ('pending','dispatched','running')
                       AND task_json LIKE '%\"type\":\"speedtest\"%'",
                    [&sid],
                    |r| r.get(0),
                )?;
                if active_count > 0 {
                    return Ok(Err("speedtest_already_running"));
                }
            }
            let initial_state = if is_local { "running" } else { "pending" };
            tx.execute(
                "INSERT INTO probe_tasks(task_id, server_id, task_json, state, created_at, updated_at)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?5)",
                params![&tid, &sid, &task_json, initial_state, now],
            )?;
            tx.commit()?;
            Ok(Ok((is_local, initial_state)))
        })
        .await
        .map_err(|_| ApiError::internal())?;

    let (is_local, initial_state) = match enqueue_res {
        Ok(v) => v,
        Err("not_found") => return Err(ApiError::not_found("server_not_found")),
        Err("speedtest_already_running") => {
            return Err(ApiError::conflict("speedtest_already_running"));
        }
        Err(_) => return Err(ApiError::internal()),
    };

    if is_local {
        probe.spawn_local_task(task_id.clone(), task_type);
    } else {
        probe.enqueue_remote_task(
            &id,
            PendingTask {
                task_id: task_id.clone(),
                task: task_type,
                created_at: now,
            },
        );
    }

    Ok(Reply::ok(json!({
        "task_id": task_id,
        "server_id": id,
        "state": initial_state,
    })))
}

#[derive(Deserialize)]
struct TaskStatusQuery {
    #[serde(default)]
    wait: Option<u64>,
    #[serde(default)]
    since_state: Option<String>,
}

async fn read_task_status_row(
    probe_db: &crate::modules::probe::storage::ProbeDb,
    server_id: &str,
    task_id: &str,
    expire: bool,
) -> Result<Option<(String, serde_json::Value)>, ApiError> {
    let sid = server_id.to_owned();
    let tid = task_id.to_owned();
    let now = unix_now_secs();
    probe_db
        .call("read manual task", move |conn| {
            if expire {
                let _ = expire_stale_tasks(conn, now)?;
            }
            conn.query_row(
                "SELECT state, message, result_json FROM probe_tasks WHERE server_id=?1 AND task_id=?2",
                params![&sid, &tid],
                |row| {
                    let st: String = row.get(0)?;
                    let result = row
                        .get::<_, Option<String>>(2)?
                        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok());
                    Ok((
                        st.clone(),
                        json!({
                            "server_id": sid,
                            "task_id": tid,
                            "state": st,
                            "message": row.get::<_, Option<String>>(1)?,
                            "result": result
                        }),
                    ))
                },
            )
            .optional()
        })
        .await
        .map_err(|_| ApiError::internal())
}

async fn task_status_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    Path((id, tid)): Path<(String, String)>,
    q: Result<Query<TaskStatusQuery>, QueryRejection>,
) -> Result<Reply, ApiError> {
    verify_owner(&probe, &headers).await?;
    if !valid_probe_id(&id) || !valid_probe_id(&tid) {
        return Err(ApiError::bad_request("invalid_id"));
    }
    let (wait_secs, since_state) = match q {
        Ok(Query(q)) => (q.wait.unwrap_or(0).min(MAX_LONG_POLL_SECS), q.since_state),
        Err(_) => (0, None),
    };
    let probe_db = probe.require_db()?;
    // Subscribe before reading DB so no completion/cancel event can slip through the gap.
    let mut rx = probe.subscribe_task_events();
    let mut shutdown_rx = probe.subscribe_shutdown();

    let (mut cur_state, mut body) = read_task_status_row(&probe_db, &id, &tid, false)
        .await?
        .ok_or_else(|| ApiError::not_found("task_not_found"))?;

    let is_active = |st: &str| matches!(st, "pending" | "dispatched" | "running");
    if wait_secs > 0
        && is_active(&cur_state)
        && since_state.as_deref().is_none_or(|s| s == cur_state)
        && !probe.is_shutting_down()
    {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(wait_secs);
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            tokio::select! {
                _ = shutdown_rx.changed() => break,
                _ = tokio::time::sleep(remaining) => break,
                ev = rx.recv() => {
                    match ev {
                        Ok(changed_id) if changed_id == tid => {
                            if let Some((next_state, next_body)) = read_task_status_row(&probe_db, &id, &tid, false).await? {
                                cur_state = next_state;
                                body = next_body;
                            }
                            break;
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                            if let Some((next_state, next_body)) = read_task_status_row(&probe_db, &id, &tid, false).await?
                                && (!is_active(&next_state) || since_state.as_deref().is_some_and(|s| s != next_state))
                            {
                                cur_state = next_state;
                                body = next_body;
                                break;
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                        _ => {}
                    }
                }
            }
        }
        if is_active(&cur_state)
            && let Some((_, refreshed)) = read_task_status_row(&probe_db, &id, &tid, true).await?
        {
            body = refreshed;
        }
    }
    Ok(Reply::ok(body))
}

#[derive(Deserialize)]
struct IpStatusQuery {
    #[serde(default)]
    wait: Option<u64>,
    #[serde(default)]
    after: Option<i64>,
    #[serde(default)]
    families: Option<String>,
}

fn ip_families_settled(
    rows: &[serde_json::Value],
    inflight: &[u8],
    target_families: &[u8],
    after: i64,
) -> bool {
    target_families.iter().all(|fam| {
        !inflight.contains(fam)
            || rows.iter().any(|r| {
                r["ip_version"].as_u64() == Some(*fam as u64)
                    && r["snapshot_id"].as_i64().unwrap_or(0) > after
            })
    })
}

async fn ip_status_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    q: Result<Query<IpStatusQuery>, QueryRejection>,
) -> Result<Reply, ApiError> {
    verify_owner(&probe, &headers).await?;
    if !valid_probe_id(&id) {
        return Err(ApiError::bad_request("invalid_id"));
    }
    let (wait_secs, after, target_families) = match q {
        Ok(Query(q)) => {
            let fams: Vec<u8> = q
                .families
                .as_deref()
                .unwrap_or("")
                .split(',')
                .filter_map(|s| s.trim().parse::<u8>().ok())
                .filter(|v| *v == 4 || *v == 6)
                .collect();
            (
                q.wait.unwrap_or(0).min(MAX_LONG_POLL_SECS),
                q.after.unwrap_or(0),
                fams,
            )
        }
        Err(_) => (0, 0, Vec::new()),
    };
    let probe_db = probe.require_db()?;
    let mut rx = probe.subscribe_ip_events();
    let mut shutdown_rx = probe.subscribe_shutdown();

    let read_rows = |sid: &str| {
        let probe_db = Arc::clone(&probe_db);
        let s = sid.to_owned();
        async move {
            probe_db
                .call("read IP results", move |conn| queries::ip_rows(conn, &s))
                .await
                .map_err(|_| ApiError::internal())
        }
    };

    let mut quality = read_rows(&id).await?;
    let mut inflight = probe.inflight_ip_families(&id);
    if wait_secs > 0
        && !target_families.is_empty()
        && !ip_families_settled(&quality, &inflight, &target_families, after)
        && !probe.is_shutting_down()
    {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(wait_secs);
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            tokio::select! {
                _ = shutdown_rx.changed() => break,
                _ = tokio::time::sleep(remaining) => break,
                ev = rx.recv() => {
                    match ev {
                        Ok(changed_sid) if changed_sid == id => {
                            quality = read_rows(&id).await?;
                            inflight = probe.inflight_ip_families(&id);
                            if ip_families_settled(&quality, &inflight, &target_families, after) {
                                break;
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                            quality = read_rows(&id).await?;
                            inflight = probe.inflight_ip_families(&id);
                            if ip_families_settled(&quality, &inflight, &target_families, after) {
                                break;
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                        _ => {}
                    }
                }
            }
        }
    }
    Ok(Reply::ok(json!({
        "current": quality,
        "inflight_families": inflight,
    })))
}

async fn cancel_task_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    Path((id, task_id)): Path<(String, String)>,
) -> Result<Reply, ApiError> {
    verify_owner(&probe, &headers).await?;
    if !valid_probe_id(&id) || !valid_probe_id(&task_id) {
        return Err(ApiError::bad_request("invalid_id"));
    }
    let now = unix_now_secs();
    let sid = id.clone();
    let tid = task_id.clone();
    let probe_db = probe.require_db()?;
    probe_db
        .call("cancel probe task", move |conn| {
            conn.execute(
                "UPDATE probe_tasks SET state='cancelled', updated_at=?3 WHERE task_id=?1 AND server_id=?2 AND state IN ('pending','dispatched','running')",
                params![&tid, &sid, now],
            )
        })
        .await
        .map_err(|_| ApiError::internal())?;
    probe.cancel_task(&id, &task_id);
    Ok(Reply::ok(json!({ "cancelled": true, "task_id": task_id })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RefreshIpRequest {
    #[serde(default)]
    ip_version: Option<u8>,
}

async fn refresh_ip_quality_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Result<Json<RefreshIpRequest>, JsonRejection>,
) -> Result<Reply, ApiError> {
    verify_owner(&probe, &headers).await?;
    if !valid_probe_id(&id) {
        return Err(ApiError::bad_request("invalid_server_id"));
    }
    let req_v = body
        .map_err(|_| ApiError::bad_request("invalid_json"))?
        .0
        .ip_version;
    if req_v.is_some_and(|v| v != 4 && v != 6) {
        return Err(ApiError::bad_request("invalid_ip_version"));
    }
    let sid = id.clone();
    let probe_db = probe.require_db()?;
    let ips: Option<(Option<String>, Option<String>, i64)> = probe_db
        .call("load server ips for refresh", move |conn| {
            conn.query_row(
                "SELECT CASE WHEN ipv4_error IS NULL THEN ipv4 END,
                        CASE WHEN ipv6_error IS NULL THEN ipv6 END,
                        (SELECT COALESCE(MAX(id),0) FROM ip_quality_snapshots
                         WHERE server_id=?1 AND is_current=1)
                 FROM servers WHERE id=?1",
                [&sid],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
        })
        .await
        .map_err(|_| ApiError::internal())?;
    let Some((v4, v6, after)) = ips else {
        return Err(ApiError::not_found("server_not_found"));
    };

    let addresses = json!({"4":v4,"6":v6});
    let mut started = Vec::new();
    if req_v.is_none_or(|v| v == 4)
        && let Some(ip) = v4
        && probe.spawn_ip_refresh(id.clone(), 4, ip, IpRefreshScope::All)
    {
        started.push(4);
    }
    if req_v.is_none_or(|v| v == 6)
        && let Some(ip) = v6
        && probe.spawn_ip_refresh(id.clone(), 6, ip, IpRefreshScope::All)
    {
        started.push(6);
    }
    Ok(Reply::ok(json!({
        "started_families": started,
        "inflight_families": probe.inflight_ip_families(&id),
        "addresses": addresses,
        "after": after,
    })))
}

#[derive(Deserialize)]
struct CompareQuery {
    #[serde(default)]
    ids: Option<String>,
}

async fn compare_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    q: Result<Query<CompareQuery>, QueryRejection>,
) -> Result<Reply, ApiError> {
    let tz = verify_owner_with_tz(&probe, &headers).await?;
    let Query(q) = q.map_err(|_| ApiError::bad_request("invalid_query"))?;
    let ids: Vec<String> = q
        .ids
        .as_deref()
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    for id in &ids {
        if !valid_probe_id(id) {
            return Err(ApiError::bad_request("invalid_server_id"));
        }
    }
    let probe_db = probe.require_db()?;
    let offline_timeout = probe.cached_config().offline_timeout_secs;
    let body = queries::get_compare(&probe_db, &ids, tz, offline_timeout)
        .await
        .map_err(|_| ApiError::internal())?;
    Ok(Reply::ok(body))
}

async fn get_settings_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
) -> Result<Reply, ApiError> {
    verify_owner(&probe, &headers).await?;
    let probe_db = probe.require_db()?;
    let body = queries::get_settings(&probe_db, probe.health_json())
        .await
        .map_err(|_| ApiError::internal())?;
    Ok(Reply::ok(body))
}

async fn put_settings_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    body: Result<Json<AgentConfig>, JsonRejection>,
) -> Result<Reply, ApiError> {
    verify_owner(&probe, &headers).await?;
    let Json(mut cfg) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
    cfg.intervals.validate().map_err(ApiError::bad_request)?;
    for target in &cfg.enabled_net_targets {
        if !is_valid_target_id(target) {
            return Err(ApiError::bad_request("unknown_net_target"));
        }
    }
    cfg.enabled_services.retain(|s| s != "copilot");
    for svc in &cfg.enabled_services {
        if find_service(svc).is_none() {
            return Err(ApiError::bad_request("unknown_service_id"));
        }
    }
    cfg.offline_timeout_secs = cfg.offline_timeout_secs.clamp(120, 3600);
    if let Some(nics) = &mut cfg.nic_filter {
        nics.retain(|n| !n.trim().is_empty() && n.len() <= 32);
    }

    let now = unix_now_secs();
    let probe_db = probe.require_db()?;
    let saved_cfg = probe_db
        .call("update probe settings", move |conn| {
            let ver: i64 = conn
                .query_row(
                    "SELECT config_version FROM probe_settings WHERE singleton=1",
                    [],
                    |r| r.get(0),
                )
                .unwrap_or(1)
                + 1;
            cfg.config_version = ver;
            let encoded = serde_json::to_string(&cfg).unwrap_or_else(|_| "{}".to_owned());
            conn.execute(
                "UPDATE probe_settings SET config_version=?1, config_json=?2, updated_at=?3 WHERE singleton=1",
                params![ver, encoded, now],
            )?;
            Ok(cfg)
        })
        .await
        .map_err(|_| ApiError::internal())?;
    let new_ver = saved_cfg.config_version;
    probe.set_cached_config(saved_cfg);
    Ok(Reply::ok(json!({ "config_version": new_ver })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PutApiKeyRequest {
    provider: String,
    api_key: String,
}

async fn put_api_key_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    body: Result<Json<PutApiKeyRequest>, JsonRejection>,
) -> Result<Reply, ApiError> {
    verify_owner(&probe, &headers).await?;
    let Json(input) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
    if !is_valid_key_provider(&input.provider) {
        return Err(ApiError::bad_request("unknown_ip_provider"));
    }
    let trimmed = input.api_key.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 {
        return Err(ApiError::bad_request("invalid_api_key"));
    }
    let secrets = probe
        .secrets
        .as_ref()
        .map_err(|code| ApiError::service_unavailable(code))?;
    let probe_db = probe.require_db()?;
    let sealed = secrets
        .seal(&input.provider, trimmed)
        .map_err(|_| ApiError::internal())?;
    let hint = mask_key_hint(trimmed);
    let prov = input.provider.clone();
    let h = hint.clone();
    let now = unix_now_secs();
    probe_db
        .call("save encrypted ip api key", move |conn| {
            conn.execute(
                "INSERT INTO probe_api_keys(provider, encrypted_value, hint, updated_at)
                 VALUES(?1, ?2, ?3, ?4)
                 ON CONFLICT(provider) DO UPDATE SET
                   encrypted_value=excluded.encrypted_value,
                   hint=excluded.hint,
                   updated_at=excluded.updated_at",
                params![&prov, &sealed, &h, now],
            )
        })
        .await
        .map_err(|_| ApiError::internal())?;
    probe.refresh_key_health().await;
    Ok(Reply::ok(
        json!({ "provider": input.provider, "configured": true, "hint": hint }),
    ))
}

async fn delete_api_key_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    Path(provider): Path<String>,
) -> Result<Reply, ApiError> {
    verify_owner(&probe, &headers).await?;
    if !is_valid_key_provider(&provider) {
        return Err(ApiError::bad_request("unknown_ip_provider"));
    }
    let p = provider.clone();
    let probe_db = probe.require_db()?;
    probe_db
        .call("delete ip api key", move |conn| {
            conn.execute("DELETE FROM probe_api_keys WHERE provider=?1", [&p])
        })
        .await
        .map_err(|_| ApiError::internal())?;
    probe.refresh_key_health().await;
    Ok(Reply::ok(json!({ "provider": provider, "deleted": true })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PruneRequest {
    older_than_days: u32,
}

async fn prune_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    body: Result<Json<PruneRequest>, JsonRejection>,
) -> Result<Reply, ApiError> {
    verify_owner(&probe, &headers).await?;
    let Json(input) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
    let days = input.older_than_days.clamp(1, 3650);
    let probe_db = probe.require_db()?;
    let deleted = probe_db
        .call("prune probe history", move |conn| {
            prune_history_older_than(conn, days)
        })
        .await
        .map_err(|_| ApiError::internal())?;
    Ok(Reply::ok(
        json!({ "deleted_rows": deleted, "older_than_days": days }),
    ))
}

// ── Agent Endpoints (independent device identity, strictly scoped) ──────────

async fn agent_register_handler(
    State(probe): State<Arc<ProbeState>>,
    body: Result<Json<RegisterRequest>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let Json(req) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
    if !valid_probe_id(&req.server_id) || req.server_id == "local-hub" {
        return Err(ApiError::bad_request("invalid_server_id"));
    }
    let install = req.enrollment_token.starts_with("phubi_");
    if !install && !req.enrollment_token.starts_with("phubr_") {
        return Err(ApiError::unauthorized());
    }
    let enroll_hash = sha256_bytes(&req.enrollment_token);
    let device_secret = random_hex(32).map_err(|_| ApiError::internal())?;
    let device_token = format!("phubp.{}.{}", req.server_id, device_secret);
    let device_hash = sha256_bytes(&device_token);
    let now = unix_now_secs();
    let sid = req.server_id.clone();
    let agent_ver = clean_text(Some(req.agent_version), 32);
    let static_json = req
        .static_info
        .as_ref()
        .and_then(|s| serde_json::to_string(s).ok());

    let probe_db = probe.require_db()?;
    let cfg = probe_db
        .call("register probe agent", move |conn| {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let row: Option<(Option<Vec<u8>>, Option<i64>, i64)> = tx
                .query_row(
                    "SELECT CASE WHEN ?2 THEN install_hash ELSE enrollment_token_hash END,
                     CASE WHEN ?2 THEN install_expires_at ELSE enrollment_expires_at END, revoked
                     FROM servers WHERE id=?1 AND is_local=0 AND device_token_hash IS NULL",
                    params![sid, install],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let Some((Some(expected), Some(exp), revoked)) = row else {
                return Ok(None);
            };
            if revoked != 0
                || exp <= now
                || expected.len() != 32
                || !bool::from(expected.as_slice().ct_eq(&enroll_hash))
            {
                return Ok(None);
            }
            // Consume one-time enrollment token atomically and issue independent device credential.
            tx.execute(
                "UPDATE servers SET
                    install_hash=NULL, install_expires_at=NULL, enrollment_token_hash=NULL,
                    enrollment_expires_at=NULL,
                    device_token_hash=?2,
                    revoked=0,
                    agent_version=?3,
                    static_info_json=COALESCE(?4, static_info_json),
                    last_seen_at=?5,
                    updated_at=?5
                 WHERE id=?1",
                params![
                    &sid,
                    device_hash.as_slice(),
                    &agent_ver,
                    static_json.as_deref(),
                    now
                ],
            )?;
            let cfg = crate::modules::probe::storage::load_agent_config(&tx)?;
            tx.commit()?;
            Ok(Some(cfg))
        })
        .await
        .map_err(|_| ApiError::internal())?
        .ok_or_else(ApiError::unauthorized)?;

    let resp = RegisterResponse {
        server_id: req.server_id,
        device_token,
        config: cfg,
        server_time: now,
    };
    Ok(Reply::ok(json!(resp)))
}

#[derive(Deserialize)]
struct AgentReportQuery {
    #[serde(default)]
    config_version: Option<i64>,
}

async fn mark_tasks_dispatched_and_notify(
    probe: &ProbeState,
    probe_db: &crate::modules::probe::storage::ProbeDb,
    server_id: &str,
    pending_tasks: &[PendingTask],
    now: i64,
) {
    if pending_tasks.is_empty() {
        return;
    }
    let pending_ids: Vec<String> = pending_tasks.iter().map(|t| t.task_id.clone()).collect();
    let notify_ids = pending_ids.clone();
    let sid = server_id.to_owned();
    let _ = probe_db
        .call("mark pending tasks dispatched", move |conn| {
            let _ = expire_stale_tasks(conn, now)?;
            for tid in &pending_ids {
                conn.execute(
                    "UPDATE probe_tasks SET state='dispatched', updated_at=?2 WHERE task_id=?1 AND server_id=?3 AND state='pending'",
                    params![tid, now, &sid],
                )?;
            }
            Ok(())
        })
        .await;
    for tid in &notify_ids {
        probe.notify_task(tid);
    }
}

async fn agent_report_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    q: Result<Query<AgentReportQuery>, QueryRejection>,
    body: Result<Json<ReportBatch>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let authed_server_id = authenticate_agent(&probe, &headers).await?;
    let probe_db = probe.require_db()?;
    let Json(batch) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
    if batch.server_id != authed_server_id {
        return Err(ApiError::unauthorized());
    }
    if batch.items.len() > MAX_REPORT_BATCH_ITEMS {
        return Err(ApiError::bad_request("batch_too_large"));
    }
    if batch
        .items
        .iter()
        .filter_map(|item| item.public_ips.as_ref())
        .any(|obs| {
            [(false, &obs.ipv4), (true, &obs.ipv6)]
                .into_iter()
                .any(|(v6, value)| {
                    value.as_ref().is_some_and(|ip| {
                        !ip.parse()
                            .is_ok_and(|addr| probe_core::public_ip::valid_exit(addr, v6))
                    })
                })
        })
    {
        return Err(ApiError::bad_request("invalid_ip_family"));
    }
    let client_cfg_ver = q.ok().and_then(|Query(q)| q.config_version);
    let needs_tz = batch
        .items
        .iter()
        .any(|i| i.metrics.is_some() || i.traffic_sample.is_some());
    let tz = if needs_tz {
        probe.hub_time_zone().await
    } else {
        chrono_tz::Asia::Hong_Kong
    };
    let agent_ver = clean_text(Some(batch.agent_version), 32);
    let items = batch.items;
    let sid = authed_server_id.clone();
    let cached_cfg = probe.cached_config();
    let now = unix_now_secs();
    let (pending_tasks, cancelled_task_ids) =
        probe.take_pending_and_cancelled_for_agent(&authed_server_id, now);
    let dispatch_ids: Vec<String> = pending_tasks.iter().map(|t| t.task_id.clone()).collect();
    let dispatch_ids_for_tx = dispatch_ids.clone();

    let mut outcome = probe_db
        .call("ingest agent report batch", move |conn| {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let out = ingest_report_items_in_tx(
                &tx,
                &sid,
                &agent_ver,
                &items,
                tz,
                Some(&cached_cfg),
                client_cfg_ver,
            )?;
            if !dispatch_ids_for_tx.is_empty() {
                let _ = expire_stale_tasks(&tx, now)?;
                for tid in &dispatch_ids_for_tx {
                    tx.execute(
                        "UPDATE probe_tasks SET state='dispatched', updated_at=?2 WHERE task_id=?1 AND server_id=?3 AND state='pending'",
                        params![tid, now, &sid],
                    )?;
                }
            }
            tx.commit()?;
            Ok(out)
        })
        .await
        .map_err(|_| ApiError::internal())?;

    for (ipv, ip) in outcome.changed_ips {
        probe.spawn_ip_refresh(authed_server_id.clone(), ipv, ip, IpRefreshScope::All);
    }
    for tid in &outcome.updated_task_ids {
        probe.notify_task(tid);
    }
    for tid in &dispatch_ids {
        probe.notify_task(tid);
    }

    outcome.ack.pending_tasks = pending_tasks;
    outcome.ack.cancelled_task_ids = cancelled_task_ids;

    Ok(Reply::ok(json!(outcome.ack)))
}

#[derive(Deserialize)]
struct AgentTasksQuery {
    #[serde(default)]
    config_version: Option<i64>,
    #[serde(default)]
    heartbeat: Option<u8>,
    #[serde(default)]
    wait: Option<u64>,
}

async fn agent_tasks_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    q: Result<Query<AgentTasksQuery>, QueryRejection>,
) -> Result<Reply, ApiError> {
    let authed_server_id = authenticate_agent(&probe, &headers).await?;
    let probe_db = probe.require_db()?;
    let (client_ver, is_heartbeat, wait_secs) = match q {
        Ok(Query(q)) => (
            q.config_version.unwrap_or(0),
            q.heartbeat == Some(1),
            q.wait.unwrap_or(0).min(MAX_LONG_POLL_SECS),
        ),
        Err(_) => (0, false, 0),
    };
    let mut now = unix_now_secs();
    if is_heartbeat {
        let sid = authed_server_id.clone();
        let _ = probe_db
            .call("record agent heartbeat", move |conn| {
                conn.execute(
                    "UPDATE servers SET last_seen_at=?2, updated_at=?2 WHERE id=?1 AND is_local=0",
                    params![&sid, now],
                )
            })
            .await;
    }

    let (my_gen, notifier) = probe.register_agent_waiter(&authed_server_id);
    let notified = notifier.notified();
    tokio::pin!(notified);
    notified.as_mut().enable();

    let mut current_ver = probe.cached_config_version();
    if wait_secs > 0
        && client_ver == current_ver
        && !probe.has_pending_or_cancelled(&authed_server_id, now)
        && !probe.is_shutting_down()
    {
        let mut shutdown_rx = probe.subscribe_shutdown();
        tokio::select! {
            _ = notified => {}
            _ = shutdown_rx.changed() => {}
            _ = tokio::time::sleep(Duration::from_secs(wait_secs)) => {}
        }
        now = unix_now_secs();
        current_ver = probe.cached_config_version();
    }

    // If a newer poll replaced this connection while waiting, never steal its pending tasks.
    if !probe.is_current_agent_waiter(&authed_server_id, my_gen) {
        return Ok(Reply::ok(json!(TasksPollResponse {
            config_version: current_ver,
            config: None,
            pending_tasks: Vec::new(),
            cancelled_task_ids: Vec::new(),
            server_time: now,
        })));
    }

    let config = if client_ver != current_ver {
        Some(probe.cached_config())
    } else {
        None
    };

    let (pending_tasks, cancelled_task_ids) =
        probe.take_pending_and_cancelled_for_agent(&authed_server_id, now);
    mark_tasks_dispatched_and_notify(&probe, &probe_db, &authed_server_id, &pending_tasks, now)
        .await;

    let resp = TasksPollResponse {
        config_version: current_ver,
        config,
        pending_tasks,
        cancelled_task_ids,
        server_time: now,
    };
    Ok(Reply::ok(json!(resp)))
}
