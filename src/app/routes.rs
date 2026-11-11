use crate::core::{identity, storage::Database, sync};
use axum::{Json, Router, extract::DefaultBodyLimit, routing::get};
use serde::Serialize;
use std::sync::Arc;
#[path = "offline.rs"]
mod offline;

pub(super) fn router(database: Arc<Database>) -> Router {
    Router::new()
        .merge(crate::modules::finance::http::routes())
        .merge(crate::modules::time::todos::http::routes())
        .merge(crate::modules::time::projects::http::routes())
        .merge(crate::modules::time::todo_series::http::routes())
        .merge(crate::modules::time::events::http::routes())
        .merge(crate::modules::time::recurrence::http::routes())
        .merge(crate::modules::time::page::routes())
        .merge(crate::modules::finance::page::routes())
        .merge(crate::core::http::asset_routes())
        .merge(offline::routes())
        .merge(crate::core::search::routes())
        .route("/health", get(health))
        .merge(identity::http::routes())
        .merge(sync::http::routes())
        .layer(DefaultBodyLimit::max(32 * 1024))
        .merge(crate::modules::mail::http::routes())
        .merge(crate::modules::material::http::routes())
        .merge(crate::modules::vault::http::routes())
        .merge(sync::http::vault_routes())
        .with_state(database)
}

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse { status: "ok" })
}
