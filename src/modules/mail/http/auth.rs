use super::{Body, body};
use crate::core::{
    http::{ApiError, Reply},
    identity::{self, Credential},
    storage::Database,
    sync,
};
use crate::modules::mail::hosted_auth;
use crate::modules::mail::{config::Config, oauth, secrets::Secrets};
use axum::{
    extract::{Path, Query, State, rejection::QueryRejection},
    http::HeaderMap,
    response::Redirect,
};
use serde_json::json;
use std::sync::Arc;

pub(super) async fn hosted_provision(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    b: Body<hosted_auth::Provision>,
) -> Result<Reply, ApiError> {
    Credential::from_headers(&headers)?;
    hosted_auth::provision(db, headers, id, body(b)?).await
}
pub(super) async fn hosted_authorize(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    b: Body<hosted_auth::Authorize>,
) -> Result<Reply, ApiError> {
    Credential::from_headers(&headers)?;
    hosted_auth::authorize(db, headers, id, body(b)?).await
}

pub(super) async fn config(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    identity::authorized(db, credential, move |_, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("mail")?;
        let c = Config::load().map_err(oauth::provider_error)?;
        Ok(Reply::ok(json!({
            "graph": c.graph.is_some(),
            "gmail": c.gmail.is_some(),
            "hosted": c.hosted.is_some(),
            "hosted_domains": c.hosted.as_ref().map(|h| h.domains.clone()).unwrap_or_default(),
            "hosted_provisioning": c.hosted.as_ref().is_some_and(|h| h.binary.is_file() && h.config_file.is_file()),
            "cloud_origins": c.cloud_origins.iter().map(|u| u.origin().ascii_serialization()).collect::<Vec<_>>(),
            "credentials_ready": Secrets::load(&c).is_ok()
        })))
    }).await
}
pub(super) async fn oauth_start(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    b: Body<oauth::Start>,
) -> Result<Reply, ApiError> {
    Credential::from_headers(&headers)?;
    oauth::start(db, headers, id, body(b)?).await
}
pub(super) async fn oauth_callback(
    State(db): State<Arc<Database>>,
    q: Result<Query<oauth::Callback>, QueryRejection>,
) -> Redirect {
    let result = match q {
        Ok(Query(q)) => oauth::callback(db, q).await,
        Err(_) => Err(ApiError::bad_request("invalid_query")),
    };
    Redirect::to(result.unwrap_or("/mail?authorization=failed"))
}
pub(super) async fn cloud_authorize(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    b: Body<oauth::CloudLogin>,
) -> Result<Reply, ApiError> {
    Credential::from_headers(&headers)?;
    oauth::cloud_authorize(db, headers, id, body(b)?).await
}
pub(super) async fn cloud_select(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    b: Body<oauth::CloudSelect>,
) -> Result<Reply, ApiError> {
    Credential::from_headers(&headers)?;
    oauth::cloud_select(db, headers, id, body(b)?).await
}
