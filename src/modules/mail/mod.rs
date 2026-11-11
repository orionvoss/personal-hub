//! Mailbox-specific local objects, immutable content, and formal remote adapters.
pub(crate) mod commands;
pub(crate) mod config;
mod driver;
pub(crate) mod effects;
pub(crate) mod hosted_auth;
pub(crate) mod http;
mod ingestion;
mod model;
mod oauth;
pub(crate) mod page;
pub(crate) mod providers;
pub(crate) mod queries;
mod rules;
pub(crate) mod secrets;
pub(crate) mod storage;
use crate::core::{
    http::{ApiError, Reply},
    identity::Device,
};
pub(crate) use driver::{recover_inflight, shutdown};
pub(crate) use effects::validate_effect;
pub(crate) use model::*;
pub(crate) use rules::RuleVersion;
pub(crate) fn sync_canonical(value: serde_json::Value) -> Result<String, ApiError> {
    let mut r: Mutation = serde_json::from_value(value)
        .map_err(|_| ApiError::bad_request("invalid_decision_command"))?;
    r.normalize().map_err(ApiError::bad_request)?;
    if matches!(
        r.operation,
        Operation::Queue { .. } | Operation::Execute {} | Operation::Resolve { .. }
    ) {
        return Err(ApiError::bad_request("mail_explicit_operation_required"));
    }
    serde_json::to_string(&r).map_err(|_| ApiError::internal())
}
pub(crate) fn sync_command(
    tx: &rusqlite::Transaction<'_>,
    device: Device,
    value: serde_json::Value,
) -> Result<Reply, ApiError> {
    let canonical = sync_canonical(value)?;
    commands::mutate(
        tx,
        device,
        serde_json::from_str(&canonical).map_err(|_| ApiError::internal())?,
    )
}
