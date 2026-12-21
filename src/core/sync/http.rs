use super::EntityAdapter;
use crate::core::{
    http::{ApiError, Reply},
    identity::{self as auth, Credential, Scope},
    storage::Database,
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
use std::sync::Arc;

pub(crate) fn routes(entities: &'static [&'static EntityAdapter]) -> Router<Arc<Database>> {
    Router::new()
        .route("/sync/push", post(push))
        .route(
            "/sync/changes",
            get(move |state, headers, query| pull(state, headers, query, entities)),
        )
        .route(
            "/sync/modules/{scope}/changes",
            get(move |state, headers, scope, query| {
                module_pull(state, headers, scope, query, entities)
            }),
        )
}

async fn push(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<super::Push>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        super::check_generation(&headers, &device)?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        super::push(transaction, device, request)
    })
    .await
}

async fn pull(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    query: Result<Query<super::Pull>, QueryRejection>,
    entities: &'static [&'static EntityAdapter],
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized_read(database, credential, move |transaction, device| {
        super::check_generation(&headers, &device)?;
        let Query(query) = query.map_err(|_| ApiError::bad_request("invalid_query"))?;
        super::changes::pull(transaction, entities, device, query)
    })
    .await
}

async fn module_pull(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    scope: Result<Path<Scope>, PathRejection>,
    query: Result<Query<super::Pull>, QueryRejection>,
    entities: &'static [&'static EntityAdapter],
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized_read(db, credential, move |tx, device| {
        super::check_generation(&headers, &device)?;
        let Path(scope) = scope.map_err(|_| ApiError::bad_request("invalid_sync_scope"))?;
        if scope.is_all() {
            return Err(ApiError::bad_request("invalid_sync_scope"));
        }
        device.sync_scope.check(scope)?;
        let Query(query) = query.map_err(|_| ApiError::bad_request("invalid_query"))?;
        super::changes::module_pull(tx, entities, scope, query)
    })
    .await
}
