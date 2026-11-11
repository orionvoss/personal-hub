//! Multiple execution slots, completion times and recurring-instance state.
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
use super::organization::required_relations;
use super::planning::{required_deadline, required_plan};
use crate::core::{
    http::{ApiError, Reply},
    identity::{self as auth, Credential},
    storage::Database,
    sync,
};
use crate::modules::time::relations::Relations;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Skip {
    request_id: String,
    base_version: i64,
    skipped: bool,
}
pub(super) async fn skip(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<Skip>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        super::super::mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                todo_id: id,
                base_version: r.base_version,
                operation: Operation::SetSkipped { skipped: r.skipped },
            },
        )
    })
    .await
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ScheduledDetails {
    request_id: String,
    base_version: i64,
    title: String,
    completed: bool,
    #[serde(deserialize_with = "required_completion_time")]
    completed_at: Option<String>,
    #[serde(deserialize_with = "required_deadline")]
    deadline: Option<Deadline>,
    #[serde(deserialize_with = "required_plan")]
    plan: Option<Plan>,
    extra_plans: Vec<Plan>,
    #[serde(deserialize_with = "required_relations")]
    relations: Option<Relations>,
}
fn required_completion_time<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<String>, D::Error> {
    Option::deserialize(d)
}
pub(super) async fn scheduled_details(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<ScheduledDetails>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        super::super::mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                todo_id: id,
                base_version: r.base_version,
                operation: Operation::SetScheduledDetails {
                    title: r.title,
                    deadline: r.deadline,
                    plan: r.plan,
                    extra_plans: r.extra_plans,
                    completed: r.completed,
                    completed_at: r.completed_at,
                    relations: r.relations,
                },
            },
        )
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RecurringDetails {
    request_id: String,
    base_version: i64,
    title: String,
    completed: bool,
    #[serde(deserialize_with = "required_completion_time")]
    completed_at: Option<String>,
    #[serde(deserialize_with = "required_deadline")]
    deadline: Option<Deadline>,
    #[serde(deserialize_with = "required_plan")]
    plan: Option<Plan>,
    extra_plans: Vec<Plan>,
    #[serde(deserialize_with = "required_relations")]
    relations: Option<Relations>,
    skipped: bool,
}
pub(super) async fn recurring_details(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<RecurringDetails>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("todo")?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        super::super::mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                todo_id: id,
                base_version: r.base_version,
                operation: Operation::SetRecurringDetails {
                    title: r.title,
                    deadline: r.deadline,
                    plan: r.plan,
                    extra_plans: r.extra_plans,
                    completed: r.completed,
                    completed_at: r.completed_at,
                    relations: r.relations,
                    skipped: r.skipped,
                },
            },
        )
    })
    .await
}
