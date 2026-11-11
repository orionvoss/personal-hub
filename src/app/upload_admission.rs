//! Reject invalid large uploads before Axum buffers their bodies. The domain
//! handler authenticates again in the write transaction after reading the body.
use crate::core::{
    http::ApiError,
    identity::{self, Credential},
    storage::Database,
    sync,
};
use axum::{
    extract::{Request, State},
    http::Method,
    middleware::Next,
    response::{IntoResponse, Response},
};
use std::sync::Arc;

pub(super) async fn guard(
    State(db): State<Arc<Database>>,
    request: Request,
    next: Next,
) -> Response {
    let scope = match (request.method(), request.uri().path()) {
        (&Method::POST, "/mail/blobs") => "mail",
        (&Method::POST, "/materials/blobs") => "material",
        _ => return next.run(request).await,
    };
    let headers = request.headers().clone();
    let credential = match Credential::from_headers(&headers) {
        Ok(credential) => credential,
        Err(error) => return error.into_response(),
    };
    let admission = identity::authorized(db, credential, move |_, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity(scope)?;
        if device.sync_scope.as_str() != "all" && device.baseline_required {
            return Err(ApiError::conflict("baseline_required"));
        }
        Ok(())
    })
    .await;
    match admission {
        Ok(()) => next.run(request).await,
        Err(error) => error.into_response(),
    }
}
