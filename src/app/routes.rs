use crate::core::{identity, storage::Database, sync};
use axum::{Json, Router, extract::DefaultBodyLimit, routing::get};
use serde::Serialize;
use std::sync::Arc;

pub(super) fn router(database: Arc<Database>) -> Router {
    Router::new()
        .merge(crate::modules::finance::http::routes())
        .merge(crate::modules::time::todos::http::routes())
        .merge(crate::modules::time::events::http::routes())
        .merge(crate::modules::time::recurrence::http::routes())
        .merge(crate::modules::time::page::routes())
        .route("/assets/finance-snapshot.js", get(finance_snapshot))
        .route("/health", get(health))
        .merge(identity::http::routes())
        .merge(sync::http::routes())
        .layer(DefaultBodyLimit::max(32 * 1024))
        .with_state(database)
}

async fn finance_snapshot() -> axum::response::Response {
    crate::core::http::asset(
        "text/javascript; charset=utf-8",
        include_str!("../../web/finance-snapshot.js"),
    )
}

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse { status: "ok" })
}

#[cfg(test)]
mod tests;
