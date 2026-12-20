//! Owner HTTP endpoints for probe settings, and history pruning.

use super::verify_owner;
use crate::core::http::{ApiError, Reply};
use crate::modules::probe::{queries, runtime::ProbeState, storage::prune_history_older_than};
use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
    http::HeaderMap,
};
use probe_core::{
    AgentConfig, net_quality::is_valid_target_id, services::find_service, unix_now_secs,
};
use rusqlite::params;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

pub(super) async fn get_settings_handler(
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

pub(super) async fn put_settings_handler(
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
    if !(120..=3600).contains(&cfg.offline_timeout_secs) {
        return Err(ApiError::bad_request("invalid_offline_timeout"));
    }
    if let Some(nics) = &mut cfg.nic_filter {
        nics.retain(|n| !n.trim().is_empty() && n.len() <= 32);
    }

    let now = unix_now_secs();
    let probe_db = probe.require_db()?;
    let saved_cfg = probe_db
        .call("update probe settings", move |conn| {
            let ver: i64 = conn.query_row(
                "SELECT config_version FROM probe_settings WHERE singleton=1",
                [],
                |r| r.get::<_, i64>(0),
            )? + 1;
            cfg.config_version = ver;
            let encoded = serde_json::to_string(&cfg)
                .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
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
pub(super) struct PruneRequest {
    older_than_days: u32,
}

pub(super) async fn prune_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    body: Result<Json<PruneRequest>, JsonRejection>,
) -> Result<Reply, ApiError> {
    verify_owner(&probe, &headers).await?;
    let Json(input) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
    if !(1..=3650).contains(&input.older_than_days) {
        return Err(ApiError::bad_request("invalid_retention_days"));
    }
    let days = input.older_than_days;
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
