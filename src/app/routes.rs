use super::{assets, offline};
use crate::core::{identity, storage::Database, sync};
use axum::{Json, Router, extract::DefaultBodyLimit, middleware, routing::get};
use serde::Serialize;
use std::sync::Arc;

pub(super) fn router(database: Arc<Database>) -> Router {
    Router::new()
        .merge(crate::modules::finance::http::routes())
        .merge(crate::modules::time::todos::http::routes())
        .merge(crate::modules::time::projects::http::routes())
        .merge(crate::modules::time::todo_series::http::routes())
        .merge(crate::modules::time::events::http::routes())
        .merge(crate::modules::time::recurrence::http::routes())
        .merge(assets::routes())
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
        .layer(middleware::from_fn_with_state(
            Arc::clone(&database),
            super::upload_admission::guard,
        ))
        .with_state(database)
}

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse { status: "ok" })
}
