//! Local, dependency-free browser entry. All data goes through formal APIs.
use crate::core::{http::asset, storage::Database};
use axum::{Router, response::Response, routing::get};
use std::sync::Arc;
pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/", get(index))
        .route("/calendar", get(index))
        .route("/assets/calendar.css", get(css))
        .route("/assets/calendar.js", get(js))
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
