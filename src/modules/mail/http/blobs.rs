use crate::core::{
    http::{ApiError, Reply},
    identity::{self, Credential},
    storage::Database,
    sync,
};
use crate::modules::mail::{rules, storage};
use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, header},
    response::{IntoResponse, Response},
};
use std::sync::Arc;

pub(super) async fn upload(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    identity::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("mail")?;
        if headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            != Some("application/octet-stream")
        {
            return Err(ApiError::bad_request("mail_blob_content_type"));
        }
        if device.sync_scope.as_str() != "all" && device.baseline_required {
            return Err(ApiError::conflict("baseline_required"));
        }
        Ok(Reply::ok(
            serde_json::to_value(storage::put_blob(tx, &bytes)?)
                .map_err(|_| ApiError::internal())?,
        ))
    })
    .await
}
pub(super) async fn download(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(hash): Path<String>,
) -> Result<Response, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    let bytes = identity::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("mail")?;
        if !rules::hash(&hash) {
            return Err(ApiError::bad_request("invalid_mail_blob_hash"));
        }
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
