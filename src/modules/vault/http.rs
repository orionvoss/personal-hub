use super::{HEADER_ID, HeaderData, ItemData, Mutation, Operation, commands, queries};
use crate::core::{
    http::{ApiError, Reply},
    identity::{self as auth, Credential},
    storage::Database,
    sync,
};
use axum::{
    Json, Router,
    extract::{
        DefaultBodyLimit, Path, Query, State,
        rejection::{JsonRejection, PathRejection, QueryRejection},
    },
    http::HeaderMap,
    routing::get,
};
use serde::Deserialize;
use std::sync::Arc;

pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/vault/status", get(status))
        .route("/vault/header", get(header).post(initialize).put(rewrap))
        .route("/vault/items", get(list).post(create))
        .route("/vault/items/{id}", get(read).put(replace).delete(delete))
        .layer(DefaultBodyLimit::max(128 * 1024))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HeaderBody {
    request_id: String,
    base_version: i64,
    data: HeaderData,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    request_id: String,
    id: String,
    base_version: i64,
    data: ItemData,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Replace {
    request_id: String,
    base_version: i64,
    data: ItemData,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Delete {
    request_id: String,
    base_version: i64,
}

async fn status(State(db): State<Arc<Database>>, headers: HeaderMap) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    auth::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("vault")?;
        queries::status(tx)
    })
    .await
}
async fn header(State(db): State<Arc<Database>>, headers: HeaderMap) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    auth::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("vault")?;
        queries::header(tx)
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
        device.sync_scope.check_entity("vault")?;
        let Query(q) = q.map_err(|_| ApiError::bad_request("invalid_query"))?;
        queries::list(tx, q)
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
        device.sync_scope.check_entity("vault")?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_vault_item_id"))?;
        queries::item(tx, &id)
    })
    .await
}
async fn initialize(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<HeaderBody>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    auth::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("vault")?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        commands::mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                vault_object_id: HEADER_ID.into(),
                base_version: r.base_version,
                operation: Operation::Initialize { data: r.data },
            },
        )
    })
    .await
}
async fn rewrap(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<HeaderBody>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    auth::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("vault")?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        commands::mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                vault_object_id: HEADER_ID.into(),
                base_version: r.base_version,
                operation: Operation::Rewrap { data: r.data },
            },
        )
    })
    .await
}
async fn create(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<Create>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    auth::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("vault")?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        if r.base_version != 0 {
            return Err(ApiError::bad_request("invalid_vault_mutation"));
        }
        commands::mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                vault_object_id: r.id,
                base_version: r.base_version,
                operation: Operation::Put { data: r.data },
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
        device.sync_scope.check_entity("vault")?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_vault_item_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        if r.base_version < 1 {
            return Err(ApiError::bad_request("invalid_vault_mutation"));
        }
        commands::mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                vault_object_id: id,
                base_version: r.base_version,
                operation: Operation::Put { data: r.data },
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
        device.sync_scope.check_entity("vault")?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_vault_item_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        commands::mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                vault_object_id: id,
                base_version: r.base_version,
                operation: Operation::Delete {},
            },
        )
    })
    .await
}
