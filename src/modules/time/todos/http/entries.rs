//! Todo creation, basic state changes and authenticated reads.
use std::sync::Arc;

use axum::{
    Json,
    extract::{
        Path, State,
        rejection::{JsonRejection, PathRejection},
    },
    http::HeaderMap,
};
use serde::Deserialize;

use super::super::{Deadline, List, Mutation, Operation, Plan};
use crate::core::{
    http::{ApiError, Reply},
    identity::{self as auth, Credential},
    storage::Database,
    sync,
};
use crate::modules::time::relations::Relations;
use axum::extract::{Query, rejection::QueryRejection};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Create {
    request_id: String,
    id: String,
    base_version: i64,
    title: String,
    deadline: Option<Deadline>,
    plan: Option<Plan>,
    relations: Option<Relations>,
    #[serde(default, deserialize_with = "optional_plans")]
    extra_plans: Option<Vec<Plan>>,
    completed: Option<bool>,
    #[serde(default, deserialize_with = "optional_completion_time")]
    completed_at: Option<Option<String>>,
}
fn optional_plans<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Vec<Plan>>, D::Error> {
    Vec::deserialize(d).map(Some)
}
fn optional_completion_time<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Option<String>>, D::Error> {
    Option::deserialize(d).map(Some)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Title {
    request_id: String,
    base_version: i64,
    title: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Completion {
    request_id: String,
    base_version: i64,
    completed: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Delete {
    request_id: String,
    base_version: i64,
}
pub(super) async fn create(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<Create>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        super::super::mutate(
            transaction,
            device,
            Mutation {
                request_id: request.request_id,
                todo_id: request.id,
                base_version: request.base_version,
                operation: if request.extra_plans.is_some()
                    || request.completed.is_some()
                    || request.completed_at.is_some()
                {
                    Operation::CreateScheduled {
                        title: request.title,
                        deadline: request.deadline,
                        plan: request.plan,
                        extra_plans: request.extra_plans.unwrap_or_default(),
                        completed: request.completed.unwrap_or(false),
                        completed_at: request.completed_at.flatten(),
                        relations: request.relations,
                    }
                } else if let Some(relations) = request.relations {
                    Operation::CreateOrganized {
                        title: request.title,
                        deadline: request.deadline,
                        plan: request.plan,
                        relations,
                    }
                } else {
                    match (request.plan, request.deadline) {
                        (Some(plan), deadline) => Operation::CreateWithPlan {
                            title: request.title,
                            deadline,
                            plan,
                        },
                        (None, Some(deadline)) => Operation::CreateWithDeadline {
                            title: request.title,
                            deadline,
                        },
                        (None, None) => Operation::Create {
                            title: request.title,
                        },
                    }
                },
            },
        )
    })
    .await
}

pub(super) async fn title(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<Title>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_id"))?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        super::super::mutate(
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

pub(super) async fn completion(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<Completion>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_id"))?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        super::super::mutate(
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

pub(super) async fn delete(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<Delete>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_id"))?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        super::super::mutate(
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

pub(super) async fn read(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_id"))?;
        super::super::read(transaction, &id)
    })
    .await
}

pub(super) async fn list(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    query: Result<Query<List>, QueryRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        let Query(query) = query.map_err(|_| ApiError::bad_request("invalid_query"))?;
        super::super::list(transaction, query)
    })
    .await
}
