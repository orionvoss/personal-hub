use super::{Action, Mutation, Operation, SeriesData, commands, queries};
use crate::core::{
    http::{ApiError, Reply},
    identity::{self as auth, Credential},
    storage::Database,
    sync,
};
use axum::{
    Json, Router,
    extract::{
        Path, Query, State,
        rejection::{JsonRejection, PathRejection, QueryRejection},
    },
    http::HeaderMap,
    routing::{get, post},
};
use serde::Deserialize;
use std::sync::Arc;
pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/todo-series", get(list).post(create))
        .route("/todo-series/occurrences", get(occurrences))
        .route("/todo-series/{id}", get(read).put(replace).delete(delete))
        .route("/todo-series/{id}/end", post(end))
        .route(
            "/todo-series/{id}/occurrences/{date}/materialize",
            post(materialize),
        )
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    request_id: String,
    id: String,
    base_version: i64,
    data: SeriesData,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Replace {
    request_id: String,
    base_version: i64,
    data: SeriesData,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Delete {
    request_id: String,
    base_version: i64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct End {
    request_id: String,
    base_version: i64,
    date: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Materialize {
    request_id: String,
    series_version: i64,
    action: Action,
    completed_at: Option<String>,
}
async fn create(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<Create>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    auth::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        commands::mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                todo_series_id: r.id,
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
    let cred = Credential::from_headers(&headers)?;
    auth::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_series_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        commands::mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                todo_series_id: id,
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
    let cred = Credential::from_headers(&headers)?;
    auth::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_series_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        commands::mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                todo_series_id: id,
                base_version: r.base_version,
                operation: Operation::Delete {},
            },
        )
    })
    .await
}
async fn end(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<End>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    auth::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_series_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        commands::mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                todo_series_id: id,
                base_version: r.base_version,
                operation: Operation::End { date: r.date },
            },
        )
    })
    .await
}
async fn materialize(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    path: Result<Path<(String, String)>, PathRejection>,
    body: Result<Json<Materialize>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    auth::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        let Path((id, date)) = path.map_err(|_| ApiError::bad_request("invalid_todo_series_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        commands::mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                todo_series_id: id,
                base_version: r.series_version,
                operation: Operation::Materialize {
                    date,
                    action: r.action,
                    completed_at: r.completed_at,
                },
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
    let cred = Credential::from_headers(&headers)?;
    auth::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_series_id"))?;
        queries::read(tx, &id)
    })
    .await
}
async fn list(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    q: Result<Query<queries::List>, QueryRejection>,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    auth::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        let Query(q) = q.map_err(|_| ApiError::bad_request("invalid_query"))?;
        queries::list(tx, q)
    })
    .await
}
async fn occurrences(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    q: Result<Query<queries::Range>, QueryRejection>,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    auth::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        let Query(q) = q.map_err(|_| ApiError::bad_request("invalid_query"))?;
        queries::range(tx, q)
    })
    .await
}
