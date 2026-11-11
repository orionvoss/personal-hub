//! Formal mail routes and shared authenticated mutation handling.
mod auth;
mod blobs;
mod mutations;
mod operations;
mod read;

use auth::{
    cloud_authorize, cloud_select, config, hosted_authorize, hosted_provision, oauth_callback,
    oauth_start,
};
use blobs::{download, upload};
use mutations::{
    annotate, command, create_account, create_draft, delete_draft, replace_draft, update_account,
};
use operations::{execute, queue, resolve};
use read::{accounts, content, drafts, folders, messages, operations, read};

use super::{commands, model::Mutation};
use crate::core::{
    http::{ApiError, Reply},
    identity::{self, Credential},
    storage::Database,
    sync,
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, rejection::JsonRejection},
    http::HeaderMap,
    routing::{get, post},
};
use std::sync::Arc;

pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/mail/config", get(config))
        .route("/mail/objects/{id}", get(read))
        .route("/mail/accounts", get(accounts).post(create_account))
        .route("/mail/accounts/{id}", get(read).put(update_account))
        .route("/mail/folders", get(folders))
        .route("/mail/messages", get(messages))
        .route("/mail/messages/{id}", get(read))
        .route("/mail/messages/{id}/local", axum::routing::put(annotate))
        .route("/mail/messages/{id}/content", get(content))
        .route("/mail/drafts", get(drafts).post(create_draft))
        .route(
            "/mail/drafts/{id}",
            get(read).put(replace_draft).delete(delete_draft),
        )
        .route("/mail/operations", get(operations).post(queue))
        .route("/mail/operations/{id}", get(read))
        .route("/mail/operations/{id}/execute", post(execute))
        .route("/mail/operations/{id}/resolve", post(resolve))
        .route("/mail/commands", post(command))
        .route("/mail/accounts/{id}/oauth/start", post(oauth_start))
        .route("/mail/oauth/callback", get(oauth_callback))
        .route("/mail/accounts/{id}/cloud/authorize", post(cloud_authorize))
        .route("/mail/accounts/{id}/cloud/select", post(cloud_select))
        .route(
            "/mail/accounts/{id}/hosted/provision",
            post(hosted_provision),
        )
        .route(
            "/mail/accounts/{id}/hosted/authorize",
            post(hosted_authorize),
        )
        .route("/mail/blobs/{hash}", get(download))
        .layer(DefaultBodyLimit::max(128 * 1024))
        .merge(
            Router::new()
                .route("/mail/blobs", post(upload))
                .layer(DefaultBodyLimit::max(2 * 1024 * 1024)),
        )
}
type Body<T> = Result<Json<T>, JsonRejection>;
fn body<T>(b: Body<T>) -> Result<T, ApiError> {
    b.map(|Json(v)| v)
        .map_err(|_| ApiError::bad_request("invalid_json"))
}
async fn change(
    db: Arc<Database>,
    headers: HeaderMap,
    request: Result<Mutation, ApiError>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    identity::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("mail")?;
        commands::mutate(tx, device, request?)
    })
    .await
}
