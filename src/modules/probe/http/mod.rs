//! HTTP routes for Probe module:
//! - Owner management APIs (/probe/api/*) reuse main Personal Hub owner session + CSRF checks.
//! - Agent endpoints (/probe/agent/*) use independent per-server credentials scoped strictly
//!   to that server_id and never access other servers or Personal Hub business data.

mod agent;
mod servers;
mod settings;
mod tasks;

use super::runtime::ProbeState;
use crate::core::{
    dates,
    http::ApiError,
    identity::{self, Credential},
};
use axum::{
    Router,
    extract::DefaultBodyLimit,
    http::HeaderMap,
    routing::{delete, get, post, put},
};
use chrono_tz::Tz;
use probe_core::{MAX_REGISTER_BODY_BYTES, MAX_REPORT_BODY_BYTES};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub(super) const MAX_LONG_POLL_SECS: u64 = 25;

pub(crate) fn routes(probe: Arc<ProbeState>) -> Router<Arc<crate::core::storage::Database>> {
    let owner_api = Router::new()
        .route("/probe/api/overview", get(servers::overview_handler))
        .route("/probe/api/servers", post(servers::create_server_handler))
        .route(
            "/probe/api/servers/{id}",
            get(servers::server_detail_handler)
                .put(servers::update_server_handler)
                .delete(servers::delete_server_handler),
        )
        .route(
            "/probe/api/servers/{id}/metrics",
            get(servers::server_metrics_handler),
        )
        .route(
            "/probe/api/servers/{id}/net-quality",
            get(servers::server_net_quality_handler),
        )
        .route(
            "/probe/api/servers/{id}/enrollment",
            post(servers::regen_enrollment_handler),
        )
        .route(
            "/probe/api/servers/{id}/revoke",
            post(servers::revoke_agent_handler),
        )
        .route(
            "/probe/api/servers/{id}/tasks",
            post(tasks::trigger_task_handler),
        )
        .route(
            "/probe/api/servers/{id}/tasks/{task_id}/cancel",
            post(tasks::cancel_task_handler),
        )
        .route(
            "/probe/api/servers/{id}/ip-quality/refresh",
            post(tasks::refresh_ip_quality_handler),
        )
        .route("/probe/api/compare", get(servers::compare_handler))
        .route(
            "/probe/api/servers/{id}/tasks/{task_id}",
            get(tasks::task_status_handler),
        )
        .route(
            "/probe/api/servers/{id}/ip-quality",
            get(tasks::ip_status_handler),
        )
        .route(
            "/probe/api/settings",
            get(settings::get_settings_handler).put(settings::put_settings_handler),
        )
        .route("/probe/api/api-keys", put(settings::put_api_key_handler))
        .route(
            "/probe/api/api-keys/{provider}",
            delete(settings::delete_api_key_handler),
        )
        .route(
            "/probe/api/maintenance/prune",
            post(settings::prune_handler),
        )
        .layer(DefaultBodyLimit::max(64 * 1024));

    let agent_api = Router::new()
        .route(
            "/probe/agent/register",
            post(agent::agent_register_handler)
                .layer(DefaultBodyLimit::max(MAX_REGISTER_BODY_BYTES)),
        )
        .route(
            "/probe/agent/report",
            post(agent::agent_report_handler).layer(DefaultBodyLimit::max(MAX_REPORT_BODY_BYTES)),
        )
        .route(
            "/probe/agent/tasks",
            get(agent::agent_tasks_handler).layer(DefaultBodyLimit::max(1024)),
        );

    owner_api.merge(agent_api).with_state(probe)
}

/// Authenticate owner browser/program session against the main Personal Hub database.
pub(super) async fn verify_owner(probe: &ProbeState, headers: &HeaderMap) -> Result<(), ApiError> {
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
pub(super) async fn verify_owner_with_tz(
    probe: &ProbeState,
    headers: &HeaderMap,
) -> Result<Tz, ApiError> {
    let credential = Credential::from_headers(headers)?;
    identity::authorized_read(Arc::clone(&probe.main_db), credential, |tx, device| {
        if !device.sync_scope.is_all() {
            return Err(ApiError::conflict("sync_scope_mismatch"));
        }
        Ok(dates::hub_zone(tx)?)
    })
    .await
}

pub(super) fn sha256_bytes(value: &str) -> [u8; 32] {
    Sha256::digest(value.as_bytes()).into()
}

pub(super) fn clean_text(raw: Option<String>, max_chars: usize) -> String {
    raw.unwrap_or_default()
        .trim()
        .chars()
        .take(max_chars)
        .collect()
}
