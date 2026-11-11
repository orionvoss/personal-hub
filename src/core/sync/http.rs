use crate::core::{
    http::{ApiError, Reply},
    identity::{self as auth, Credential, Scope},
    storage::Database,
};
use axum::{
    Json, Router,
    extract::{
        DefaultBodyLimit, Path, Query, State,
        rejection::{JsonRejection, PathRejection, QueryRejection},
    },
    http::HeaderMap,
    routing::{get, post},
};
use std::sync::Arc;

pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/sync/push", post(push))
        .route("/sync/changes", get(pull))
        .route("/sync/ack", post(ack))
        .route("/sync/modules/{scope}/changes", get(module_pull))
        .route("/sync/modules/{scope}/ack", post(module_ack))
        .route("/sync/conflicts", get(conflict_list))
        .route("/sync/conflicts/{id}", get(conflict_detail))
        .route(
            "/sync/conflicts/{id}/decision",
            post(conflict_decide).layer(DefaultBodyLimit::max(512 * 1024)),
        )
        .route("/sync/conflicts/{id}/apply", post(conflict_apply))
        .route("/sync/history/{kind}/{id}", get(history))
}
pub(crate) fn vault_routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/vault/conflicts/{id}", get(vault_conflict_detail))
        .route(
            "/vault/conflicts/{id}/decision",
            post(vault_conflict_decide),
        )
        .route("/vault/conflicts/{id}/apply", post(vault_conflict_apply))
        .layer(DefaultBodyLimit::max(128 * 1024))
}
fn conflict_channel(tx: &rusqlite::Transaction<'_>, id: &str, vault: bool) -> Result<(), ApiError> {
    let conflict = super::conflicts::Conflict::read(tx, id)?;
    if (conflict.entity_type == "vault") != vault {
        return Err(ApiError::bad_request(if vault {
            "vault_conflict_required"
        } else {
            "vault_browser_required"
        }));
    }
    Ok(())
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct HistoryQuery {
    version: i64,
}
async fn history(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path((kind, id)): Path<(String, String)>,
    q: Result<Query<HistoryQuery>, QueryRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        super::check_generation(&headers, &device)?;
        device.sync_scope.check_entity(&kind)?;
        let version = q
            .map_err(|_| ApiError::bad_request("invalid_query"))?
            .0
            .version;
        if !crate::core::identity::valid_id(&id) || version < 0 {
            return Err(ApiError::bad_request("invalid_history_target"));
        }
        let snapshot = super::conflicts::historical(tx, &kind, &id, Some(version))?;
        if snapshot.is_null() && version > 0 {
            return Err(ApiError::not_found("common_base_unavailable"));
        }
        Ok(Reply::ok(
            serde_json::json!({"snapshot":snapshot,"entity_type":kind,"version":version}),
        ))
    })
    .await
}
async fn conflict_list(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    q: Result<Query<super::conflicts::List>, QueryRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        super::check_generation(&headers, &device)?;
        super::conflicts::list(
            tx,
            device.sync_scope,
            q.map_err(|_| ApiError::bad_request("invalid_query"))?.0,
        )
    })
    .await
}
async fn conflict_detail(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        super::check_generation(&headers, &device)?;
        super::conflicts::detail(tx, device.sync_scope, &id, false)
    })
    .await
}
async fn conflict_decide(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Result<Json<super::conflicts::Decision>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        super::check_generation(&headers, &device)?;
        conflict_channel(tx, &id, false)?;
        super::conflicts::decide(
            tx,
            &device,
            &id,
            body.map_err(|_| ApiError::bad_request("invalid_json"))?.0,
        )
    })
    .await
}
async fn conflict_apply(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Result<Json<super::conflicts::Apply>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        super::check_generation(&headers, &device)?;
        conflict_channel(tx, &id, false)?;
        super::conflicts::apply(
            tx,
            device,
            &id,
            body.map_err(|_| ApiError::bad_request("invalid_json"))?.0,
        )
    })
    .await
}

async fn vault_conflict_detail(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        super::check_generation(&headers, &device)?;
        super::conflicts::detail(tx, device.sync_scope, &id, true)
    })
    .await
}
async fn vault_conflict_decide(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Result<Json<super::conflicts::Decision>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        super::check_generation(&headers, &device)?;
        conflict_channel(tx, &id, true)?;
        super::conflicts::decide(
            tx,
            &device,
            &id,
            body.map_err(|_| ApiError::bad_request("invalid_json"))?.0,
        )
    })
    .await
}
async fn vault_conflict_apply(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Result<Json<super::conflicts::Apply>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        super::check_generation(&headers, &device)?;
        conflict_channel(tx, &id, true)?;
        super::conflicts::apply(
            tx,
            device,
            &id,
            body.map_err(|_| ApiError::bad_request("invalid_json"))?.0,
        )
    })
    .await
}

async fn push(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<super::model::Push>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        super::check_generation(&headers, &device)?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        super::records::push(transaction, device, request)
    })
    .await
}

async fn pull(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    query: Result<Query<super::model::Pull>, QueryRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        super::check_generation(&headers, &device)?;
        let Query(query) = query.map_err(|_| ApiError::bad_request("invalid_query"))?;
        super::changes::pull(transaction, device, query)
    })
    .await
}

async fn ack(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<super::model::Ack>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        super::check_generation(&headers, &device)?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        super::changes::ack(transaction, device, request)
    })
    .await
}

async fn module_pull(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    scope: Result<Path<Scope>, PathRejection>,
    query: Result<Query<super::model::Pull>, QueryRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        super::check_generation(&headers, &device)?;
        let Path(scope) = scope.map_err(|_| ApiError::bad_request("invalid_sync_scope"))?;
        super::module_changes::check_request(&headers, &device, scope)?;
        let Query(query) = query.map_err(|_| ApiError::bad_request("invalid_query"))?;
        super::module_changes::pull(tx, device, query)
    })
    .await
}

async fn module_ack(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    scope: Result<Path<Scope>, PathRejection>,
    body: Result<Json<super::model::Ack>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        super::check_generation(&headers, &device)?;
        let Path(scope) = scope.map_err(|_| ApiError::bad_request("invalid_sync_scope"))?;
        super::module_changes::check_request(&headers, &device, scope)?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        super::module_changes::ack(tx, device, request)
    })
    .await
}
