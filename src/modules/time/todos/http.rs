//! Route registration and request handlers for entries, planning, organization, and execution.
use super::{Deadline, List, Mutation, Operation, Plan, mutate, queries};
use crate::{
    core::{
        http::{ApiError, Reply},
        identity::{self as auth, Credential, Scope},
        storage::Database,
        sync,
    },
    modules::time::relations::Relations,
};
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
use std::sync::Arc;

pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/todos", get(list_handler).post(create_handler))
        .route(
            "/todos/{id}",
            get(read_handler)
                .put(details_handler)
                .delete(delete_handler),
        )
        .route("/todos/{id}/deadline", put(deadline_handler))
        .route("/todos/{id}/plan", put(plan_handler))
        .route("/todos/{id}/details", put(planned_details_handler))
        .route("/todos/{id}/relations", put(relations_handler))
        .route(
            "/todos/{id}/organized-details",
            put(organized_details_handler),
        )
        .route(
            "/todos/{id}/scheduled-details",
            put(scheduled_details_handler),
        )
        .route(
            "/todos/{id}/recurring-details",
            put(recurring_details_handler),
        )
        .route("/todos/{id}/title", put(title_handler))
        .route("/todos/{id}/completion", put(completion_handler))
        .route("/todos/{id}/skip", put(skip_handler))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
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
struct PlanChange {
    request_id: String,
    base_version: i64,
    #[serde(deserialize_with = "required_plan")]
    plan: Option<Plan>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlannedDetails {
    request_id: String,
    base_version: i64,
    title: String,
    completed: bool,
    #[serde(deserialize_with = "required_deadline")]
    deadline: Option<Deadline>,
    #[serde(deserialize_with = "required_plan")]
    plan: Option<Plan>,
}
fn required_plan<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Plan>, D::Error> {
    Option::deserialize(deserializer)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RelationsChange {
    request_id: String,
    base_version: i64,
    #[serde(deserialize_with = "required_relations")]
    relations: Option<Relations>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OrganizedDetails {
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
fn required_relations<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Relations>, D::Error> {
    Option::deserialize(d)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Skip {
    request_id: String,
    base_version: i64,
    skipped: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScheduledDetails {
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
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RecurringDetails {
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

async fn create_handler(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<Create>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        device.access_scope.check(Scope::Time)?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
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

async fn title_handler(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<Title>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        device.access_scope.check(Scope::Time)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_id"))?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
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

async fn completion_handler(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<Completion>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        device.access_scope.check(Scope::Time)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_id"))?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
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

async fn delete_handler(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<Delete>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        device.access_scope.check(Scope::Time)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_id"))?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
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

async fn read_handler(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized_read(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        device.access_scope.check(Scope::Time)?;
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
        device.access_scope.check(Scope::Time)?;
        let Query(query) = query.map_err(|_| ApiError::bad_request("invalid_query"))?;
        queries::list(transaction, query)
    })
    .await
}

async fn deadline_handler(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<DeadlineChange>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        device.access_scope.check(Scope::Time)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_id"))?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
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

async fn details_handler(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<Details>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        device.access_scope.check(Scope::Time)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_id"))?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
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

async fn plan_handler(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<PlanChange>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        device.access_scope.check(Scope::Time)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_id"))?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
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

async fn planned_details_handler(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<PlannedDetails>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        device.access_scope.check(Scope::Time)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_id"))?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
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

async fn relations_handler(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<RelationsChange>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        device.access_scope.check(Scope::Time)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            transaction,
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

async fn organized_details_handler(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<OrganizedDetails>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        device.access_scope.check(Scope::Time)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            transaction,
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

async fn skip_handler(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<Skip>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        device.access_scope.check(Scope::Time)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            transaction,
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

async fn scheduled_details_handler(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<ScheduledDetails>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        device.access_scope.check(Scope::Time)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            transaction,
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

async fn recurring_details_handler(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<RecurringDetails>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        device.access_scope.check(Scope::Time)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            transaction,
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
