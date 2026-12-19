//! HTTP routes for Probe module:
//! - Owner management APIs (/probe/api/*) reuse main Personal Hub owner session + CSRF checks.
//! - Agent endpoints (/probe/agent/*) use independent per-server credentials scoped strictly
//!   to that server_id and never access other servers or Personal Hub business data.

use super::{
    billing::{BillingCycle, parse_price_scaled, validate_currency},
    ingest::ingest_report_items,
    ip_quality::{IpRefreshScope, is_valid_key_provider},
    queries,
    runtime::{ProbeState, expire_stale_tasks},
    secrets::mask_key_hint,
    storage::{load_agent_config, prune_history_older_than},
};
use crate::core::{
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
use probe_core::{
    AgentConfig, MAX_REPORT_BATCH_ITEMS, MAX_REPORT_BODY_BYTES, PendingTask, RegisterRequest,
    RegisterResponse, ReportBatch, SpeedtestPreset, TaskType, TasksPollResponse,
    net_quality::is_valid_target_id, random_hex, services::find_service, unix_now_secs,
    valid_probe_id,
};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use subtle::ConstantTimeEq;

const ENROLL_TTL_SECS: i64 = 86_400; // 24h one-time enrollment token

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
        .route("/probe/api/billing", get(billing_handler))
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

fn server_origin_from_request(headers: &HeaderMap) -> String {
    if let Ok(public) = std::env::var("PERSONAL_HUB_PUBLIC_ORIGIN") {
        let trimmed = public.trim().trim_end_matches('/');
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
    }
    let host = headers
        .get(axum::http::header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("127.0.0.1:3000");
    format!("http://{host}")
}

fn build_install_command(origin: &str, server_id: &str) -> String {
    let safe_origin = origin.replace('\'', "");
    let insecure_env = if safe_origin.starts_with("http://") {
        "env PERSONAL_HUB_AGENT_ALLOW_INSECURE_LOOPBACK=1 "
    } else {
        ""
    };
    format!(
        "id -u personal-hub-agent >/dev/null 2>&1 || useradd --system --no-create-home --shell /usr/sbin/nologin personal-hub-agent\n\
install -d -m 700 -o personal-hub-agent -g personal-hub-agent /etc/personal-hub-agent /var/lib/personal-hub-agent\n\
printf '粘贴一次性注册令牌并回车（不会回显或写入 shell 历史）: '\n\
IFS= read -rs PHUB_TOKEN; printf '\\n'\n\
printf '%s' \"$PHUB_TOKEN\" | runuser -u personal-hub-agent -- {insecure_env}/usr/local/bin/personal-hub-agent register --server '{safe_origin}' --server-id '{server_id}' --config /etc/personal-hub-agent/agent.json --spool /var/lib/personal-hub-agent/spool.json --token-stdin\n\
unset PHUB_TOKEN && systemctl enable --now personal-hub-agent.service"
    )
}

fn build_quick_script_hint(origin: &str, server_id: &str) -> String {
    let safe_origin = origin.replace('\'', "");
    format!(
        "# 首次安装（含 SHA-256 校验、创建专用普通用户与 systemd 单元，令牌不写入 shell 历史）：\n\
install -m 600 /dev/null /tmp/phub-enroll.tok\n\
printf '粘贴一次性注册令牌并回车: '; IFS= read -rs PHUB_TOKEN; printf '\\n'\n\
printf '%s' \"$PHUB_TOKEN\" > /tmp/phub-enroll.tok; unset PHUB_TOKEN\n\
./install-agent.sh --from-github --systemd --server '{safe_origin}' --server-id '{server_id}' --token-file /tmp/phub-enroll.tok\n\
rm -f /tmp/phub-enroll.tok"
    )
}

// ── Owner Endpoints ──────────────────────────────────────────────────────────

async fn overview_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
) -> Result<Reply, ApiError> {
    verify_owner(&probe, &headers).await?;
    let probe_db = probe.require_db()?;
    let tz = probe.hub_time_zone().await;
    let body = queries::get_overview(&probe_db, tz, probe.secrets_opt(), probe.key_error())
        .await
        .map_err(|_| ApiError::internal())?;
    Ok(Reply::ok(body))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BillingInput {
    #[serde(default)]
    purchase_price: Option<String>,
    #[serde(default)]
    renewal_price: Option<String>,
    #[serde(default)]
    currency: Option<String>,
    #[serde(default)]
    cycle: Option<String>,
    #[serde(default)]
    purchased_at: Option<String>,
    #[serde(default)]
    expires_at: Option<String>,
    #[serde(default)]
    auto_renew: Option<bool>,
    #[serde(default)]
    notes: Option<String>,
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
    group_name: Option<String>,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    plan_name: Option<String>,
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

struct ParsedBilling {
    purchase: Option<i64>,
    renewal: Option<i64>,
    currency: String,
    cycle: Option<String>,
    purchased_at: Option<String>,
    expires_at: Option<String>,
    auto_renew: bool,
    notes: String,
}

fn parse_billing_fields(b: Option<&BillingInput>) -> Result<ParsedBilling, ApiError> {
    let Some(b) = b else {
        return Ok(ParsedBilling {
            purchase: None,
            renewal: None,
            currency: "USD".to_owned(),
            cycle: None,
            purchased_at: None,
            expires_at: None,
            auto_renew: false,
            notes: String::new(),
        });
    };
    let purchase = match b
        .purchase_price
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => Some(parse_price_scaled(raw).map_err(ApiError::bad_request)?),
        None => None,
    };
    let renewal = match b
        .renewal_price
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => Some(parse_price_scaled(raw).map_err(ApiError::bad_request)?),
        None => None,
    };
    let currency = match b.currency.as_deref().filter(|s| !s.trim().is_empty()) {
        Some(c) => validate_currency(c).map_err(ApiError::bad_request)?,
        None => "USD".to_owned(),
    };
    let cycle = match b.cycle.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(c) => BillingCycle::from_str(c)
            .ok_or_else(|| ApiError::bad_request("invalid_billing_cycle"))?
            .as_str()
            .to_owned()
            .into(),
        None => None,
    };
    let purchased_at = validate_optional_date(b.purchased_at.as_deref())?;
    let expires_at = validate_optional_date(b.expires_at.as_deref())?;
    let auto_renew = b.auto_renew.unwrap_or(false);
    let notes = b
        .notes
        .clone()
        .unwrap_or_default()
        .chars()
        .take(500)
        .collect();
    Ok(ParsedBilling {
        purchase,
        renewal,
        currency,
        cycle,
        purchased_at,
        expires_at,
        auto_renew,
        notes,
    })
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
    let group_name = clean_text(input.group_name, 32);
    let provider = clean_text(input.provider, 48);
    let plan_name = clean_text(input.plan_name, 64);
    let notes = clean_text(input.notes, 1000);
    let sort_order = input.sort_order.unwrap_or(0).clamp(-9999, 9999);
    let quota_bytes = parse_quota_bytes(input.traffic_quota_gb)?;
    let reset_day = input.traffic_reset_day.unwrap_or(1).clamp(1, 31) as i64;
    let traffic_mode = parse_traffic_mode(input.traffic_mode)?;
    let billing = parse_billing_fields(input.billing.as_ref())?;

    let enroll_token = format!(
        "phubr_{}",
        random_hex(24).map_err(|_| ApiError::internal())?
    );
    let enroll_hash = sha256_bytes(&enroll_token);
    let now = unix_now_secs();
    let expires = now + ENROLL_TTL_SECS;

    let sid = id.clone();
    let probe_db = probe.require_db()?;
    probe_db
        .call("create probe server", move |conn| {
            conn.execute(
                "INSERT INTO servers(
                    id, name, region_code, region_label, group_name, provider, plan_name, notes,
                    is_local, enabled, sort_order, enrollment_token_hash, enrollment_expires_at,
                    revoked, traffic_quota_bytes, traffic_reset_day, traffic_mode,
                    purchase_price_scaled, renewal_price_scaled, currency, billing_cycle,
                    purchased_at, expires_at, auto_renew, billing_notes, created_at, updated_at
                ) VALUES(
                    ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
                    0, 1, ?9, ?10, ?11,
                    0, ?12, ?13, ?14,
                    ?15, ?16, ?17, ?18,
                    ?19, ?20, ?21, ?22, ?23, ?23
                )",
                params![
                    &sid,
                    &name,
                    &region_code,
                    &region_label,
                    &group_name,
                    &provider,
                    &plan_name,
                    &notes,
                    sort_order,
                    enroll_hash.as_slice(),
                    expires,
                    quota_bytes,
                    reset_day,
                    &traffic_mode,
                    billing.purchase,
                    billing.renewal,
                    &billing.currency,
                    billing.cycle.as_deref(),
                    billing.purchased_at.as_deref(),
                    billing.expires_at.as_deref(),
                    billing.auto_renew as i64,
                    &billing.notes,
                    now
                ],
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

    let origin = server_origin_from_request(&headers);
    Ok(Reply {
        status: StatusCode::CREATED,
        body: json!({
            "id": id,
            "enrollment_token": enroll_token,
            "enrollment_expires_at": expires,
            "register_command": build_install_command(&origin, &id),
            "install_hint": build_quick_script_hint(&origin, &id),
        }),
    })
}

async fn server_detail_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Reply, ApiError> {
    verify_owner(&probe, &headers).await?;
    if !valid_probe_id(&id) {
        return Err(ApiError::bad_request("invalid_server_id"));
    }
    let probe_db = probe.require_db()?;
    let tz = probe.hub_time_zone().await;
    let body = queries::get_server_detail(&probe_db, &id, tz)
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
    group_name: Option<String>,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    plan_name: Option<String>,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default)]
    sort_order: Option<i64>,
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    traffic_quota_gb: Option<f64>,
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
    let region_code = clean_text(input.region_code, 8).to_ascii_uppercase();
    let region_label = clean_text(input.region_label, 32);
    let group_name = clean_text(input.group_name, 32);
    let provider = clean_text(input.provider, 48);
    let plan_name = clean_text(input.plan_name, 64);
    let notes = clean_text(input.notes, 1000);
    let sort_order = input.sort_order.unwrap_or(0).clamp(-9999, 9999);
    let enabled = input.enabled.unwrap_or(true);
    let quota_bytes = parse_quota_bytes(input.traffic_quota_gb)?;
    let reset_day = input.traffic_reset_day.unwrap_or(1).clamp(1, 31) as i64;
    let traffic_mode = parse_traffic_mode(input.traffic_mode)?;
    let billing = parse_billing_fields(input.billing.as_ref())?;
    let now = unix_now_secs();
    let sid = id.clone();
    let probe_db = probe.require_db()?;

    let updated = probe_db
        .call("update probe server", move |conn| {
            conn.execute(
                "UPDATE servers SET
                    name=?2, region_code=?3, region_label=?4, group_name=?5, provider=?6,
                    plan_name=?7, notes=?8, sort_order=?9, enabled=?10,
                    traffic_quota_bytes=?11, traffic_reset_day=?12, traffic_mode=?13,
                    purchase_price_scaled=?14, renewal_price_scaled=?15, currency=?16,
                    billing_cycle=?17, purchased_at=?18, expires_at=?19, auto_renew=?20,
                    billing_notes=?21, updated_at=?22
                 WHERE id=?1",
                params![
                    &sid,
                    &name,
                    &region_code,
                    &region_label,
                    &group_name,
                    &provider,
                    &plan_name,
                    &notes,
                    sort_order,
                    enabled as i64,
                    quota_bytes,
                    reset_day,
                    &traffic_mode,
                    billing.purchase,
                    billing.renewal,
                    &billing.currency,
                    billing.cycle.as_deref(),
                    billing.purchased_at.as_deref(),
                    billing.expires_at.as_deref(),
                    billing.auto_renew as i64,
                    &billing.notes,
                    now
                ],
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
    let enroll_token = format!(
        "phubr_{}",
        random_hex(24).map_err(|_| ApiError::internal())?
    );
    let enroll_hash = sha256_bytes(&enroll_token);
    let now = unix_now_secs();
    let expires = now + ENROLL_TTL_SECS;
    let sid = id.clone();
    let probe_db = probe.require_db()?;
    let updated = probe_db
        .call("regenerate enrollment token", move |conn| {
            conn.execute(
                "UPDATE servers SET enrollment_token_hash=?2, enrollment_expires_at=?3, revoked=0, updated_at=?4 WHERE id=?1 AND is_local=0",
                params![&sid, enroll_hash.as_slice(), expires, now],
            )
        })
        .await
        .map_err(|_| ApiError::internal())?;
    if updated == 0 {
        return Err(ApiError::not_found("server_not_found"));
    }
    let origin = server_origin_from_request(&headers);
    Ok(Reply::ok(json!({
        "id": id,
        "enrollment_token": enroll_token,
        "enrollment_expires_at": expires,
        "register_command": build_install_command(&origin, &id),
        "install_hint": build_quick_script_hint(&origin, &id),
    })))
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
                "UPDATE servers SET revoked=1, device_token_hash=NULL, enrollment_token_hash=NULL, enrollment_expires_at=NULL, updated_at=?2 WHERE id=?1 AND is_local=0",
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
    let tz = probe.hub_time_zone().await;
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
    verify_owner(&probe, &headers).await?;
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

    let sid = id.clone();
    let probe_db = probe.require_db()?;
    let task_id = format!("t-{}", random_hex(8).map_err(|_| ApiError::internal())?);
    let now = unix_now_secs();
    let task_json = serde_json::to_string(&task_type).map_err(|_| ApiError::internal())?;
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
            tx.execute(
                "INSERT INTO probe_tasks(task_id, server_id, task_json, state, created_at, updated_at)
                 VALUES(?1, ?2, ?3, 'pending', ?4, ?4)",
                params![&tid, &sid, &task_json, now],
            )?;
            tx.commit()?;
            Ok(Ok(is_local))
        })
        .await
        .map_err(|_| ApiError::internal())?;

    let is_local = match enqueue_res {
        Ok(v) => v,
        Err("not_found") => return Err(ApiError::not_found("server_not_found")),
        Err("speedtest_already_running") => {
            return Err(ApiError::conflict("speedtest_already_running"));
        }
        Err(_) => return Err(ApiError::internal()),
    };

    if is_local {
        let _ = probe.enqueue_local_task(task_id.clone(), task_type).await;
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
        "state": "pending",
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
    let req_v = body.map(|Json(b)| b.ip_version).unwrap_or(None);
    let sid = id.clone();
    let probe_db = probe.require_db()?;
    let ips: Option<(Option<String>, Option<String>)> = probe_db
        .call("load server ips for refresh", move |conn| {
            conn.query_row("SELECT ipv4, ipv6 FROM servers WHERE id=?1", [&sid], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()
        })
        .await
        .map_err(|_| ApiError::internal())?;
    let Some((v4, v6)) = ips else {
        return Err(ApiError::not_found("server_not_found"));
    };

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
    Ok(Reply::ok(json!({ "started_families": started })))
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
    verify_owner(&probe, &headers).await?;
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
    let tz = probe.hub_time_zone().await;
    let body = queries::get_compare(&probe_db, &ids, tz)
        .await
        .map_err(|_| ApiError::internal())?;
    Ok(Reply::ok(body))
}

async fn billing_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
) -> Result<Reply, ApiError> {
    verify_owner(&probe, &headers).await?;
    let probe_db = probe.require_db()?;
    let tz = probe.hub_time_zone().await;
    let body = queries::get_billing(&probe_db, tz)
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
    let body = queries::get_settings(&probe_db, probe.secrets_opt(), probe.key_error())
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
    let new_ver = probe_db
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
            Ok(ver)
        })
        .await
        .map_err(|_| ApiError::internal())?;
    probe.notify_config_version(new_ver);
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
    if !req.enrollment_token.starts_with("phubr_") {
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
            let tx = conn.transaction()?;
            let row: Option<(Option<Vec<u8>>, Option<i64>, i64)> = tx
                .query_row(
                    "SELECT enrollment_token_hash, enrollment_expires_at, revoked FROM servers WHERE id=?1 AND is_local=0",
                    [&sid],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let Some((Some(expected), Some(exp), revoked)) = row else {
                return Ok(None);
            };
            if revoked != 0
                || exp < now
                || expected.len() != 32
                || !bool::from(expected.as_slice().ct_eq(&enroll_hash))
            {
                return Ok(None);
            }
            // Consume one-time enrollment token atomically and issue independent device credential.
            tx.execute(
                "UPDATE servers SET
                    enrollment_token_hash=NULL,
                    enrollment_expires_at=NULL,
                    device_token_hash=?2,
                    revoked=0,
                    agent_version=?3,
                    static_info_json=COALESCE(?4, static_info_json),
                    last_seen_at=?5,
                    updated_at=?5
                 WHERE id=?1",
                params![&sid, device_hash.as_slice(), &agent_ver, static_json.as_deref(), now],
            )?;
            let cfg = load_agent_config(&tx)?;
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

async fn collect_agent_directives(
    probe: &ProbeState,
    probe_db: &crate::modules::probe::storage::ProbeDb,
    server_id: &str,
    now: i64,
) -> (Vec<PendingTask>, Vec<String>) {
    let (pending_tasks, mut mem_cancelled) = probe.take_pending_for_agent(server_id, now);
    let pending_ids: Vec<String> = pending_tasks.iter().map(|t| t.task_id.clone()).collect();
    let sid = server_id.to_owned();
    let db_cancelled = probe_db
        .call("expire, dispatch, and read recent cancellations", move |conn| {
            let _ = expire_stale_tasks(conn, now)?;
            for tid in &pending_ids {
                conn.execute(
                    "UPDATE probe_tasks SET state='dispatched', updated_at=?2 WHERE task_id=?1 AND server_id=?3 AND state='pending'",
                    params![tid, now, &sid],
                )?;
            }
            let mut stmt = conn.prepare(
                "SELECT task_id FROM probe_tasks WHERE server_id=?1 AND state='cancelled' AND updated_at>=?2",
            )?;
            let ids = stmt
                .query_map(params![&sid, now - 120], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(ids)
        })
        .await
        .unwrap_or_default();
    let mut cancel_set: std::collections::BTreeSet<String> = mem_cancelled.drain(..).collect();
    cancel_set.extend(db_cancelled);
    (pending_tasks, cancel_set.into_iter().collect())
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
    let client_cfg_ver = q.ok().and_then(|Query(q)| q.config_version);
    let tz = probe.hub_time_zone().await;
    let agent_ver = clean_text(Some(batch.agent_version), 32);
    let items = batch.items;
    let sid = authed_server_id.clone();

    let mut outcome = probe_db
        .call("ingest agent report batch", move |conn| {
            ingest_report_items(conn, &sid, &agent_ver, &items, tz, client_cfg_ver)
        })
        .await
        .map_err(|_| ApiError::internal())?;

    for (ipv, ip) in outcome.changed_ips {
        probe.spawn_ip_refresh(authed_server_id.clone(), ipv, ip, IpRefreshScope::All);
    }

    let now = unix_now_secs();
    let (pending_tasks, cancelled_task_ids) =
        collect_agent_directives(&probe, &probe_db, &authed_server_id, now).await;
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
}

async fn agent_tasks_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    q: Result<Query<AgentTasksQuery>, QueryRejection>,
) -> Result<Reply, ApiError> {
    let authed_server_id = authenticate_agent(&probe, &headers).await?;
    let probe_db = probe.require_db()?;
    let (client_ver, is_heartbeat) = match q {
        Ok(Query(q)) => (q.config_version.unwrap_or(0), q.heartbeat == Some(1)),
        Err(_) => (0, false),
    };
    let now = unix_now_secs();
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
    let current_ver = probe.cached_config_version();

    let config = if client_ver != current_ver {
        probe_db
            .call("load agent config on version change", |conn| {
                load_agent_config(conn)
            })
            .await
            .ok()
    } else {
        None
    };

    let (pending_tasks, cancelled_task_ids) =
        collect_agent_directives(&probe, &probe_db, &authed_server_id, now).await;

    let resp = TasksPollResponse {
        config_version: current_ver,
        config,
        pending_tasks,
        cancelled_task_ids,
        server_time: now,
    };
    Ok(Reply::ok(json!(resp)))
}
