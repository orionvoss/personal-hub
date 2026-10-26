use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{
        Path, Query, State,
        rejection::{JsonRejection, PathRejection, QueryRejection},
    },
    http::HeaderMap,
    routing::{get, put},
};
use serde::Deserialize;

use super::{Deadline, List, Mutation, Operation};
use crate::core::{
    http::{ApiError, Reply},
    identity::{self as auth, Credential},
    storage::Database,
    sync,
};

pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/todos", get(list).post(create))
        .route("/todos/{id}", get(read).put(details).delete(delete))
        .route("/todos/{id}/deadline", put(deadline))
        .route("/todos/{id}/title", put(title))
        .route("/todos/{id}/completion", put(completion))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    request_id: String,
    id: String,
    base_version: i64,
    title: String,
    deadline: Option<Deadline>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeadlineChange {
    request_id: String,
    base_version: i64,
    #[serde(deserialize_with = "required_deadline")]
    deadline: Option<Deadline>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Details {
    request_id: String,
    base_version: i64,
    title: String,
    completed: bool,
    #[serde(deserialize_with = "required_deadline")]
    deadline: Option<Deadline>,
}
fn required_deadline<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Deadline>, D::Error> {
    Option::deserialize(deserializer)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Title {
    request_id: String,
    base_version: i64,
    title: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Completion {
    request_id: String,
    base_version: i64,
    completed: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Delete {
    request_id: String,
    base_version: i64,
}

async fn create(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<Create>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        super::mutate(
            transaction,
            device,
            Mutation {
                request_id: request.request_id,
                todo_id: request.id,
                base_version: request.base_version,
                operation: match request.deadline {
                    Some(deadline) => Operation::CreateWithDeadline {
                        title: request.title,
                        deadline,
                    },
                    None => Operation::Create {
                        title: request.title,
                    },
                },
            },
        )
    })
    .await
}

async fn title(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<Title>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_id"))?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        super::mutate(
            transaction,
            device,
            Mutation {
                request_id: request.request_id,
                todo_id: id,
                base_version: request.base_version,
                operation: Operation::SetTitle {
                    title: request.title,
                },
            },
        )
    })
    .await
}

async fn completion(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<Completion>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_id"))?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        super::mutate(
            transaction,
            device,
            Mutation {
                request_id: request.request_id,
                todo_id: id,
                base_version: request.base_version,
                operation: Operation::SetCompleted {
                    completed: request.completed,
                },
            },
        )
    })
    .await
}

async fn delete(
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
        super::mutate(
            transaction,
            device,
            Mutation {
                request_id: request.request_id,
                todo_id: id,
                base_version: request.base_version,
                operation: Operation::Delete {},
            },
        )
    })
    .await
}

async fn read(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_id"))?;
        super::read(transaction, &id)
    })
    .await
}

async fn list(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    query: Result<Query<List>, QueryRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        let Query(query) = query.map_err(|_| ApiError::bad_request("invalid_query"))?;
        super::list(transaction, query)
    })
    .await
}

async fn deadline(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<DeadlineChange>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_id"))?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        super::mutate(
            transaction,
            device,
            Mutation {
                request_id: request.request_id,
                todo_id: id,
                base_version: request.base_version,
                operation: Operation::SetDeadline {
                    deadline: request.deadline,
                },
            },
        )
    })
    .await
}
async fn details(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<Details>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_id"))?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        super::mutate(
            transaction,
            device,
            Mutation {
                request_id: request.request_id,
                todo_id: id,
                base_version: request.base_version,
                operation: Operation::SetDetails {
                    title: request.title,
                    deadline: request.deadline,
                    completed: request.completed,
                },
            },
        )
    })
    .await
}
