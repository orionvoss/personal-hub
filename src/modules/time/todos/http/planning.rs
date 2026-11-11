//! Deadline and primary-plan request contracts and handlers.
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

use super::super::{Deadline, Mutation, Operation, Plan};
use crate::core::{
    http::{ApiError, Reply},
    identity::{self as auth, Credential},
    storage::Database,
    sync,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DeadlineChange {
    request_id: String,
    base_version: i64,
    #[serde(deserialize_with = "required_deadline")]
    deadline: Option<Deadline>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Details {
    request_id: String,
    base_version: i64,
    title: String,
    completed: bool,
    #[serde(deserialize_with = "required_deadline")]
    deadline: Option<Deadline>,
}
pub(super) fn required_deadline<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Deadline>, D::Error> {
    Option::deserialize(deserializer)
}
pub(super) async fn deadline(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<DeadlineChange>, JsonRejection>,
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
                operation: Operation::SetDeadline {
                    deadline: request.deadline,
                },
            },
        )
    })
    .await
}
pub(super) async fn details(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<Details>, JsonRejection>,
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PlanChange {
    request_id: String,
    base_version: i64,
    #[serde(deserialize_with = "required_plan")]
    plan: Option<Plan>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PlannedDetails {
    request_id: String,
    base_version: i64,
    title: String,
    completed: bool,
    #[serde(deserialize_with = "required_deadline")]
    deadline: Option<Deadline>,
    #[serde(deserialize_with = "required_plan")]
    plan: Option<Plan>,
}
pub(super) fn required_plan<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Plan>, D::Error> {
    Option::deserialize(deserializer)
}
pub(super) async fn plan(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<PlanChange>, JsonRejection>,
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
                operation: Operation::SetPlan { plan: request.plan },
            },
        )
    })
    .await
}
pub(super) async fn planned_details(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<PlannedDetails>, JsonRejection>,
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
                operation: Operation::SetPlannedDetails {
                    title: request.title,
                    deadline: request.deadline,
                    completed: request.completed,
                    plan: request.plan,
                },
            },
        )
    })
    .await
}
