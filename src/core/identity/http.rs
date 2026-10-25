use super::{self as auth, Credential};
use crate::core::{
    http::{ApiError, Reply},
    storage::Database,
    sync,
};
use axum::{Router, extract::State, http::HeaderMap, routing::get};
use serde_json::json;
use std::sync::Arc;

pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new().route("/devices/me", get(device))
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
