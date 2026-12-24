//! Route registration and request handlers for entries, planning, organization, and execution.
use super::{Changes, List, Mutation, Operation, mutate, queries};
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
    routing::get,
};
use serde::Deserialize;
use std::sync::Arc;

pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/todos", get(list_handler).post(create_handler))
        .route(
            "/todos/{id}",
            get(read_handler)
                .patch(update_handler)
                .delete(delete_handler),
        )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    request_id: String,
    id: String,
    base_version: i64,
    #[serde(flatten)]
    changes: Changes,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Update {
    request_id: String,
    base_version: i64,
    #[serde(flatten)]
    changes: Changes,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Delete {
    request_id: String,
    base_version: i64,
}

async fn create_handler(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<Create>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            transaction,
            device,
            Mutation {
                request_id: request.request_id,
                todo_id: request.id,
                base_version: request.base_version,
                operation: Operation::Create(request.changes),
            },
        )
    })
    .await
}

async fn update_handler(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<Update>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_id"))?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            transaction,
            device,
            Mutation {
                request_id: request.request_id,
                todo_id: id,
                base_version: request.base_version,
                operation: Operation::Update(request.changes),
            },
        )
    })
    .await
}

async fn delete_handler(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<Delete>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_id"))?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            transaction,
            device,
            Mutation {
                request_id: request.request_id,
                todo_id: id,
                base_version: request.base_version,
                operation: Operation::Delete,
            },
        )
    })
    .await
}

async fn read_handler(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized_read(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_id"))?;
        queries::read(transaction, &id)
    })
    .await
}

async fn list_handler(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    query: Result<Query<List>, QueryRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized_read(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        let Query(query) = query.map_err(|_| ApiError::bad_request("invalid_query"))?;
        queries::list(transaction, query)
    })
    .await
}
