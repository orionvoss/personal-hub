//! Route registration; request contracts and handlers are grouped by responsibility.
mod entries;
mod execution;
mod organization;
mod planning;

use crate::core::storage::Database;
use axum::{
    Router,
    routing::{get, put},
};
use std::sync::Arc;

pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/todos", get(entries::list).post(entries::create))
        .route(
            "/todos/{id}",
            get(entries::read)
                .put(planning::details)
                .delete(entries::delete),
        )
        .route("/todos/{id}/deadline", put(planning::deadline))
        .route("/todos/{id}/plan", put(planning::plan))
        .route("/todos/{id}/details", put(planning::planned_details))
        .route("/todos/{id}/relations", put(organization::relations))
        .route(
            "/todos/{id}/organized-details",
            put(organization::organized_details),
        )
        .route(
            "/todos/{id}/scheduled-details",
            put(execution::scheduled_details),
        )
        .route(
            "/todos/{id}/recurring-details",
            put(execution::recurring_details),
        )
        .route("/todos/{id}/title", put(entries::title))
        .route("/todos/{id}/completion", put(entries::completion))
        .route("/todos/{id}/skip", put(execution::skip))
}
