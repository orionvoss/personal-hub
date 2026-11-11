//! Date-based recurring tasks; each materialized occurrence is one normal Todo.
mod commands;
pub(crate) mod http;
mod model;
mod queries;
#[cfg(test)]
pub(crate) use queries::LIST_SQL;
mod rules;
pub(crate) use model::{Action, Mutation, Operation, SeriesData, TodoSeries};
pub(crate) use queries::{Range, occurrences};
pub(crate) use rules::occurrence_id;
pub(crate) fn sync_canonical(
    value: serde_json::Value,
) -> Result<String, crate::core::http::ApiError> {
    let mut request: Mutation = serde_json::from_value(value)
        .map_err(|_| crate::core::http::ApiError::bad_request("invalid_decision_command"))?;
    request
        .normalize()
        .map_err(crate::core::http::ApiError::bad_request)?;
    serde_json::to_string(&request).map_err(|_| crate::core::http::ApiError::internal())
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
