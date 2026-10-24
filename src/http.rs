use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{
        DefaultBodyLimit, Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::{
        HeaderMap, StatusCode,
        header::{CACHE_CONTROL, WWW_AUTHENTICATE},
    },
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Serialize;
use serde_json::{Value, json};

use crate::{
    auth::{self, Credential},
    storage::Database,
    sync,
};

pub fn router(database: Arc<Database>) -> Router {
    Router::new()
        .merge(crate::time::http::routes())
        .merge(crate::time::events::http::routes())
        .merge(crate::time::page::routes())
        .route("/health", get(health))
        .route("/devices/me", get(device))
        .route("/sync/push", post(push))
        .route("/sync/changes", get(pull))
        .route("/sync/ack", post(ack))
        .layer(DefaultBodyLimit::max(32 * 1024))
        .with_state(database)
}

pub struct Reply {
    pub status: StatusCode,
    pub body: Value,
}

impl Reply {
    pub fn ok(body: Value) -> Self {
        Self {
            status: StatusCode::OK,
            body,
        }
    }
    pub fn conflict(body: Value) -> Self {
        Self {
            status: StatusCode::CONFLICT,
            body,
        }
    }
    pub fn from_cached(status: u16, body: &str) -> Result<Self, ApiError> {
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

// Errors never include input, headers, SQL parameters or underlying library messages.
pub struct ApiError {
    status: StatusCode,
    code: &'static str,
}

impl ApiError {
    pub fn unauthorized() -> Self {
        Self {
            status: StatusCode::UNAUTHORIZED,
            code: "unauthorized",
        }
    }
    pub fn bad_request(code: &'static str) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            code,
        }
    }
    pub fn conflict(code: &'static str) -> Self {
        Self {
            status: StatusCode::CONFLICT,
            code,
        }
    }
    pub fn not_found(code: &'static str) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            code,
        }
    }
    pub fn internal() -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            code: "internal_error",
        }
    }
}

impl From<rusqlite::Error> for ApiError {
    fn from(_: rusqlite::Error) -> Self {
        Self::internal()
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let unauthorized = self.status == StatusCode::UNAUTHORIZED;
        let mut response = Reply {
            status: self.status,
            body: json!({"error": self.code}),
        }
        .into_response();
        if unauthorized {
            response
                .headers_mut()
                .insert(WWW_AUTHENTICATE, "Bearer".parse().expect("static header"));
        }
        response
    }
}

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse { status: "ok" })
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

async fn push(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<sync::Push>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        sync::push(transaction, device, request)
    })
    .await
}

async fn pull(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    query: Result<Query<sync::Pull>, QueryRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        let Query(query) = query.map_err(|_| ApiError::bad_request("invalid_query"))?;
        sync::pull(transaction, device, query)
    })
    .await
}

async fn ack(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<sync::Ack>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, move |transaction, device| {
        sync::check_generation(&headers, &device)?;
        let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        sync::ack(transaction, device, request)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{Body, to_bytes},
        http::{Request, header::CONTENT_TYPE},
    };
    use tower::ServiceExt;

    async fn response(request: Request<Body>) -> Response {
        let directory = tempfile::tempdir().unwrap();
        let database = Arc::new(
            Database::open(directory.path().join("hub.sqlite3"))
                .await
                .unwrap(),
        );
        let response = router(Arc::clone(&database))
            .oneshot(request)
            .await
            .unwrap();
        Arc::try_unwrap(database)
            .unwrap_or_else(|_| panic!("connection still in use"))
            .close()
            .await
            .unwrap();
        response
    }

    #[tokio::test]
    async fn health_returns_ok_json() {
        let response = response(Request::get("/health").body(Body::empty()).unwrap()).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[CONTENT_TYPE], "application/json");
        assert_eq!(
            to_bytes(response.into_body(), 1024).await.unwrap().as_ref(),
            br#"{"status":"ok"}"#
        );
    }

    #[tokio::test]
    async fn unknown_route_returns_not_found() {
        assert_eq!(
            response(Request::get("/missing").body(Body::empty()).unwrap())
                .await
                .status(),
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn health_rejects_post() {
        assert_eq!(
            response(Request::post("/health").body(Body::empty()).unwrap())
                .await
                .status(),
            StatusCode::METHOD_NOT_ALLOWED
        );
    }
}
