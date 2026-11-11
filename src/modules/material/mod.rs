//! Notes, immutable uploaded files and bookmarks share one finite sync type.
pub(crate) mod commands;
pub(crate) mod http;
mod model;
pub(crate) mod page;
pub(crate) mod queries;
mod rules;
pub(crate) mod storage;
use crate::core::{
    http::{ApiError, Reply},
    identity::Device,
};
pub(crate) use model::*;
pub(crate) fn sync_canonical(value: serde_json::Value) -> Result<String, ApiError> {
    let mut request: Mutation = serde_json::from_value(value)
        .map_err(|_| ApiError::bad_request("invalid_decision_command"))?;
    request.normalize().map_err(ApiError::bad_request)?;
    serde_json::to_string(&request).map_err(|_| ApiError::internal())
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
