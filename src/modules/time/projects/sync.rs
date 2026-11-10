//! Finite reconciliation adapter to the formal typed domain commands.
use super::{commands, model};
pub(crate) fn sync_canonical(
    command: serde_json::Value,
) -> Result<String, crate::core::http::ApiError> {
    let mut command: model::Mutation = serde_json::from_value(command)
        .map_err(|_| crate::core::http::ApiError::bad_request("invalid_decision_command"))?;
    command
        .normalize()
        .map_err(crate::core::http::ApiError::bad_request)?;
    serde_json::to_string(&command).map_err(|_| crate::core::http::ApiError::internal())
}
pub(crate) fn sync_command(
    tx: &rusqlite::Transaction<'_>,
    device: crate::core::identity::Device,
    command: serde_json::Value,
) -> Result<crate::core::http::Reply, crate::core::http::ApiError> {
    commands::mutate(
        tx,
        device,
        serde_json::from_value(command)
            .map_err(|_| crate::core::http::ApiError::bad_request("invalid_decision_command"))?,
    )
}
