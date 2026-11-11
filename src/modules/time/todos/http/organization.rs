//! Project and task relationships and their full-details endpoint.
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
pub(super) struct RelationsChange {
    request_id: String,
    base_version: i64,
    #[serde(deserialize_with = "required_relations")]
    relations: Option<Relations>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OrganizedDetails {
    request_id: String,
    base_version: i64,
    title: String,
    completed: bool,
    #[serde(deserialize_with = "required_deadline")]
    deadline: Option<Deadline>,
    #[serde(deserialize_with = "required_plan")]
    plan: Option<Plan>,
    #[serde(deserialize_with = "required_relations")]
    relations: Option<Relations>,
}
pub(super) fn required_relations<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Relations>, D::Error> {
    Option::deserialize(d)
}
pub(super) async fn relations(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<RelationsChange>, JsonRejection>,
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
                operation: Operation::SetRelations {
                    relations: r.relations,
                },
            },
        )
    })
    .await
}
pub(super) async fn organized_details(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<OrganizedDetails>, JsonRejection>,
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
                operation: Operation::SetOrganizedDetails {
                    title: r.title,
                    deadline: r.deadline,
                    plan: r.plan,
                    completed: r.completed,
                    relations: r.relations,
                },
            },
        )
    })
    .await
}
