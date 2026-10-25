//! Local, dependency-free browser entry. All data goes through formal APIs.
use crate::core::storage::Database;
use axum::{
    Router,
    response::{IntoResponse, Response},
    routing::get,
};
use std::sync::Arc;
pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/", get(index))
        .route("/calendar", get(index))
        .route("/assets/calendar.css", get(css))
        .route("/assets/calendar.js", get(js))
}
fn asset(kind: &'static str, body: &'static str) -> Response {
    ([
        ("content-type",kind),("cache-control","no-store"),
        ("x-content-type-options","nosniff"),("referrer-policy","no-referrer"),
        ("content-security-policy","default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"),
    ],body).into_response()
}
async fn index() -> Response {
    asset(
        "text/html; charset=utf-8",
        include_str!("../../../web/calendar.html"),
    )
}
async fn css() -> Response {
    asset(
        "text/css; charset=utf-8",
        include_str!("../../../web/calendar.css"),
    )
}
async fn js() -> Response {
    asset(
        "text/javascript; charset=utf-8",
        include_str!("../../../web/calendar.js"),
    )
}
