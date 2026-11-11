use super::{EventData, Mutation, Operation};
use crate::core::{
    http::{ApiError, Reply},
    identity::{self as auth, Credential},
    storage::Database,
    sync,
};
use crate::modules::time::calendar::{self, Range};
use crate::modules::time::dates;
use axum::{
    Json, Router,
    extract::{
        Path, Query, RawQuery, State,
        rejection::{JsonRejection, PathRejection, QueryRejection},
    },
    http::HeaderMap,
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;
pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/events", get(list).post(create))
        .route("/events/{id}", get(read).put(replace).delete(delete))
        .route("/calendar/resolve-time", post(resolve))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    request_id: String,
    id: String,
    base_version: i64,
    data: EventData,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Replace {
    request_id: String,
    base_version: i64,
    data: EventData,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Delete {
    request_id: String,
    base_version: i64,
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
        super::mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                event_id: r.id,
                base_version: r.base_version,
                operation: Operation::Create { data: r.data },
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
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_event_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        super::mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                event_id: id,
                base_version: r.base_version,
                operation: Operation::Replace { data: r.data },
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
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_event_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        super::mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                event_id: id,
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
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_event_id"))?;
        super::read(tx, &id)
    })
    .await
}
async fn list(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
    query: Result<Query<Range>, QueryRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        crate::modules::time::search::validate_query(raw.as_deref())
            .map_err(ApiError::bad_request)?;
        let Query(r) = query.map_err(|_| ApiError::bad_request("invalid_query"))?;
        calendar::list(tx, r)
    })
    .await
}
async fn resolve(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<dates::Resolve>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |_, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        let candidates = dates::resolve(&r).map_err(ApiError::bad_request)?;
        Ok(Reply::ok(json!({"candidates":candidates})))
    })
    .await
}
