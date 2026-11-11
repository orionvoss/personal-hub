//! Opaque client-encrypted objects. The server never decrypts vault data.
mod commands;
pub(crate) mod http;
mod model;
pub(crate) mod page;
mod queries;
#[cfg(test)]
pub(crate) use queries::LIST_SQL;
mod rules;
mod storage;
pub(crate) use model::{Data, HeaderData, ItemData, Kind, Mutation, Operation, Snapshot};
pub(crate) use rules::validate_context;
pub(crate) const HEADER_ID: &str = "vault-header";
pub(crate) const MAX_ITEMS: i64 = 10_000;
pub(crate) fn sync_canonical(
    value: serde_json::Value,
) -> Result<String, crate::core::http::ApiError> {
    let mut r: Mutation = serde_json::from_value(value)
        .map_err(|_| crate::core::http::ApiError::bad_request("invalid_decision_command"))?;
    r.normalize()
        .map_err(crate::core::http::ApiError::bad_request)?;
    serde_json::to_string(&r).map_err(|_| crate::core::http::ApiError::internal())
}
pub(crate) fn sync_command(
    tx: &rusqlite::Transaction<'_>,
    device: crate::core::identity::Device,
    value: serde_json::Value,
) -> Result<crate::core::http::Reply, crate::core::http::ApiError> {
    commands::mutate(
        tx,
        device,
        serde_json::from_value(value)
            .map_err(|_| crate::core::http::ApiError::bad_request("invalid_decision_command"))?,
    )
}
#[cfg(test)]
mod tests;
