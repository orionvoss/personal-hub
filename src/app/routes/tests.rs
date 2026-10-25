use super::*;
use axum::{
    body::{Body, to_bytes},
    http::{Request, header::CONTENT_TYPE},
};
use axum::{http::StatusCode, response::Response};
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
