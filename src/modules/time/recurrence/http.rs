use super::{
    commands::mutate,
    model::{Mutation, Operation, Rule},
    queries,
};
use crate::{
    core::{
        http::{ApiError, Reply},
        identity::{self as auth, Credential},
        storage::Database,
        sync,
    },
    modules::time::events::EventData,
};
use axum::{
    Json, Router,
    extract::{
        Path, Query, RawQuery, State,
        rejection::{JsonRejection, PathRejection, QueryRejection},
    },
    http::HeaderMap,
    routing::get,
};
use serde::Deserialize;
use std::sync::Arc;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    request_id: String,
    id: String,
    base_version: i64,
    data: EventData,
    rule: Rule,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Replace {
    request_id: String,
    base_version: i64,
    data: EventData,
    rule: Rule,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Delete {
    request_id: String,
    base_version: i64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplaceInstance {
    request_id: String,
    base_version: i64,
    data: EventData,
}
pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/event-series", get(list).post(create))
        .route("/event-series/{id}/exceptions", get(exceptions))
        .route(
            "/event-series/{id}/instances/{position}/restore",
            axum::routing::post(restore_instance),
        )
        .route("/event-series/{id}", get(read).put(replace).delete(delete))
        .route(
            "/event-series/{id}/instances/{position}",
            get(read_instance)
                .put(replace_instance)
                .delete(cancel_instance),
        )
}
async fn create(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<Create>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                series_id: r.id,
                base_version: r.base_version,
                operation: Operation::Create {
                    event: r.data,
                    rule: r.rule,
                },
            },
        )
    })
    .await
}
async fn replace(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<Replace>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_series_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                series_id: id,
                base_version: r.base_version,
                operation: Operation::Replace {
                    event: r.data,
                    rule: r.rule,
                },
            },
        )
    })
    .await
}
async fn delete(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<Delete>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_series_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                series_id: id,
                base_version: r.base_version,
                operation: Operation::Delete {},
            },
        )
    })
    .await
}
async fn read(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_series_id"))?;
        queries::read(tx, &id)
    })
    .await
}
async fn read_instance(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    path: Result<Path<(String, u32)>, PathRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        let Path((id, position)) =
            path.map_err(|_| ApiError::bad_request("invalid_instance_position"))?;
        queries::read_instance(tx, &id, position)
    })
    .await
}
async fn replace_instance(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    path: Result<Path<(String, u32)>, PathRejection>,
    body: Result<Json<ReplaceInstance>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        let Path((id, position)) =
            path.map_err(|_| ApiError::bad_request("invalid_instance_position"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                series_id: id,
                base_version: r.base_version,
                operation: Operation::ReplaceInstance {
                    position,
                    data: r.data,
                },
            },
        )
    })
    .await
}
async fn cancel_instance(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    path: Result<Path<(String, u32)>, PathRejection>,
    body: Result<Json<Delete>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        let Path((id, position)) =
            path.map_err(|_| ApiError::bad_request("invalid_instance_position"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                series_id: id,
                base_version: r.base_version,
                operation: Operation::CancelInstance { position },
            },
        )
    })
    .await
}

async fn list(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
    query: Result<Query<super::model::List>, QueryRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        crate::modules::time::search::validate_query(raw.as_deref())
            .map_err(ApiError::bad_request)?;
        let Query(query) = query.map_err(|_| ApiError::bad_request("invalid_query"))?;
        queries::list(tx, query)
    })
    .await
}
async fn exceptions(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    RawQuery(raw): RawQuery,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        if raw.as_deref().is_some_and(|query| !query.is_empty()) {
            return Err(ApiError::bad_request("invalid_query"));
        }
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_series_id"))?;
        queries::exceptions(tx, &id)
    })
    .await
}
async fn restore_instance(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    path: Result<Path<(String, u32)>, PathRejection>,
    RawQuery(raw): RawQuery,
    body: Result<Json<Delete>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        if raw.as_deref().is_some_and(|query| !query.is_empty()) {
            return Err(ApiError::bad_request("invalid_query"));
        }
        let Path((id, position)) =
            path.map_err(|_| ApiError::bad_request("invalid_instance_position"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                series_id: id,
                base_version: r.base_version,
                operation: Operation::RestoreInstance { position },
            },
        )
    })
    .await
}
