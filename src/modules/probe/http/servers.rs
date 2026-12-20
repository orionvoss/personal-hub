//! Owner HTTP endpoints for probe server inventory, enrollment, overview, metrics, and compare.

use super::{clean_text, sha256_bytes, verify_owner, verify_owner_with_tz};
use crate::core::{
    config,
    http::{ApiError, Reply},
};
use crate::modules::probe::{
    billing::{BillingCycle, parse_price_scaled, validate_currency},
    queries,
    runtime::ProbeState,
};
use axum::{
    Json,
    extract::{
        Path, Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::{HeaderMap, StatusCode},
};
use probe_core::{random_hex, unix_now_secs, valid_probe_id};
use rusqlite::params;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

const ENROLL_TTL_SECS: i64 = 86_400; // 24h one-time enrollment token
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
    let command = config::origins().agent.as_ref().map(|origin| {
        include_str!("../../../../scripts/bootstrap-agent.sh")
            .replace("@ORIGIN@", origin.as_str())
            .replace("@SERVER@", id)
            .replace("@INSTALL@", &short)
    });
    let body = json!({
        "id": id,
        "install_command": command,
        "install_expires_at": now + INSTALL_TTL,
        "enrollment_token": manual,
        "enrollment_expires_at": now + ENROLL_TTL_SECS,
    });
    Ok((
        body,
        sha256_bytes(&manual).to_vec(),
        sha256_bytes(&short).to_vec(),
    ))
}

pub(super) async fn overview_handler(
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
pub(super) struct CreateServerRequest {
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

fn validate_sort_order(value: i64) -> Result<i64, ApiError> {
    if (-9999..=9999).contains(&value) {
        Ok(value)
    } else {
        Err(ApiError::bad_request("invalid_sort_order"))
    }
}

fn validate_reset_day(value: u32) -> Result<i64, ApiError> {
    if (1..=31).contains(&value) {
        Ok(value as i64)
    } else {
        Err(ApiError::bad_request("invalid_traffic_reset_day"))
    }
}

fn parse_quota_bytes(gb: Option<f64>) -> Result<Option<i64>, ApiError> {
    match gb {
        None => Ok(None),
        Some(0.0) => Ok(None),
        Some(v) if v.is_finite() && v > 0.0 && v <= 1_000_000.0 => {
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

pub(super) async fn create_server_handler(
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
    let sort_order = validate_sort_order(input.sort_order.unwrap_or(0))?;
    let quota_bytes = parse_quota_bytes(input.traffic_quota_gb)?;
    let reset_day = validate_reset_day(input.traffic_reset_day.unwrap_or(1))?;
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

pub(super) async fn server_detail_handler(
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
pub(super) struct UpdateServerRequest {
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

pub(super) async fn update_server_handler(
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
    let sort_order = input.sort_order.map(validate_sort_order).transpose()?;
    let quota_bytes = parse_quota_bytes(input.traffic_quota_gb.flatten())?;
    let reset_day = input
        .traffic_reset_day
        .map(validate_reset_day)
        .transpose()?;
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

pub(super) async fn delete_server_handler(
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

pub(super) async fn regen_enrollment_handler(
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
                params![&sid, enroll_hash, expires, now, install_hash, now + INSTALL_TTL],
            )
        })
        .await
        .map_err(|_| ApiError::internal())?;
    if updated == 0 {
        return Err(ApiError::conflict("already_registered"));
    }
    Ok(Reply::ok(body))
}

pub(super) async fn revoke_agent_handler(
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
pub(super) struct RangeQuery {
    #[serde(default)]
    range: Option<String>,
}

pub(super) async fn server_metrics_handler(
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

pub(super) async fn server_net_quality_handler(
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
pub(super) struct CompareQuery {
    #[serde(default)]
    ids: Option<String>,
}

pub(super) async fn compare_handler(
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
