use super::{self as auth, Credential};
use crate::core::{
    http::{ApiError, Reply},
    storage::Database,
    sync,
};
use axum::{
    Json, Router,
    extract::{State, rejection::JsonRejection},
    http::HeaderMap,
    response::Response,
    routing::{get, post},
};
use serde_json::json;
use std::sync::Arc;

pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/devices/me", get(device))
        .route("/auth/login", post(login))
        .route("/auth/session", get(session))
        .route("/auth/logout", post(logout))
        .route("/auth/client", post(client))
}
async fn login(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<super::login::Login>, JsonRejection>,
) -> Result<Response, ApiError> {
    let Json(body) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
    super::login::login(db, headers, body).await
}
async fn session(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    super::login::session(db, headers).await
}
async fn logout(State(db): State<Arc<Database>>, headers: HeaderMap) -> Result<Response, ApiError> {
    super::login::logout(db, headers).await
}
async fn client(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<Option<super::login::ClientContext>>, JsonRejection>,
) -> Result<Response, ApiError> {
    super::login::client(
        db,
        headers,
        body.map_err(|_| ApiError::bad_request("invalid_json"))?.0,
    )
    .await
}

async fn device(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, |_, device| {
        let mut body = json!(device);
        body["sync_protocol"] = json!(sync::PROTOCOL);
        Ok(Reply::ok(body))
    })
    .await
}
