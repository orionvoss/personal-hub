use crate::core::{
    http::{ApiError, Reply},
    identity::{self as auth, Credential},
    storage::Database,
};
use axum::{
    Json, Router,
    extract::{
        Query, State,
        rejection::{JsonRejection, QueryRejection},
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
