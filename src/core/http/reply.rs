use super::ApiError;
use axum::{
    Json,
    http::{StatusCode, header::CACHE_CONTROL},
    response::{IntoResponse, Response},
};
use serde_json::Value;

pub(crate) struct Reply {
    pub(crate) status: StatusCode,
    pub(crate) body: Value,
}

impl Reply {
    pub(crate) fn ok(body: Value) -> Self {
        Self {
            status: StatusCode::OK,
            body,
        }
    }
    pub(crate) fn conflict(body: Value) -> Self {
        Self {
            status: StatusCode::CONFLICT,
            body,
        }
    }
    pub(crate) fn from_cached(status: u16, body: &str) -> Result<Self, ApiError> {
        let status = match status {
            200 => StatusCode::OK,
            409 => StatusCode::CONFLICT,
            _ => return Err(ApiError::internal()),
        };
        Ok(Self {
            status,
            body: serde_json::from_str(body).map_err(|_| ApiError::internal())?,
        })
    }
}

impl IntoResponse for Reply {
    fn into_response(self) -> Response {
        (self.status, [(CACHE_CONTROL, "no-store")], Json(self.body)).into_response()
    }
}
