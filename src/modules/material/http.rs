use super::{MAX_FILE_BYTES, Mutation, commands, queries, storage};
use crate::core::{
    http::{ApiError, Reply},
    identity::{self, Credential},
    storage::Database,
    sync,
};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{
        DefaultBodyLimit, Path, Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::{HeaderMap, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use std::sync::Arc;

pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/materials/entries", get(list))
        .route("/materials/entries/{id}", get(read))
        .route("/materials/commands", post(command))
        .route("/materials/blobs/{hash}", get(download))
        // A 64 KiB UTF-8 note can expand up to sixfold as escaped JSON.
        .layer(DefaultBodyLimit::max(512 * 1024))
        .merge(
            Router::new()
                .route("/materials/blobs", post(upload))
                .layer(DefaultBodyLimit::max(MAX_FILE_BYTES)),
        )
}
async fn list(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    q: Result<Query<queries::List>, QueryRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    identity::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("material")?;
        let Query(q) = q.map_err(|_| ApiError::bad_request("invalid_query"))?;
        queries::list(tx, q)
    })
    .await
}
async fn read(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    identity::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("material")?;
        queries::read(tx, &id)
    })
    .await
}
async fn command(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<Mutation>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    identity::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("material")?;
        let Json(body) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        commands::mutate(tx, device, body)
    })
    .await
}
async fn upload(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    identity::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("material")?;
        if headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            != Some("application/octet-stream")
        {
            return Err(ApiError::bad_request("material_blob_content_type"));
        }
        if device.sync_scope.as_str() != "all" && device.baseline_required {
            return Err(ApiError::conflict("baseline_required"));
        }
        Ok(Reply::ok(storage::put_blob(tx, &bytes)?))
    })
    .await
}
async fn download(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(hash): Path<String>,
) -> Result<Response, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    let bytes = identity::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("material")?;
        storage::blob(tx, &hash)
    })
    .await?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream"),
            (header::CONTENT_DISPOSITION, "attachment"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        bytes,
    )
        .into_response())
}
