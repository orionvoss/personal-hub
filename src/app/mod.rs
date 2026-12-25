//! Binary composition: command selection, lifecycle, global HTTP routes and upload admission.
mod assets;
mod maintenance;
mod runtime;
pub(crate) use runtime::entry;

use crate::core::{
    backup,
    identity::{self, Credential},
    storage::Database,
    sync,
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::Method,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Serialize;
use std::{ffi::OsString, sync::Arc};

pub(super) enum Command {
    Serve,
    Storage,
    Collect,
    Prune(i64),
    Inspect,
    Entry(Vec<OsString>),
    Owner(identity::Command),
    Backup(backup::Command),
    Probe(crate::modules::probe::Command),
}

pub(super) fn parse_cli(arguments: Vec<OsString>) -> Result<Command, String> {
    if let [cmd, n] = arguments.as_slice()
        && cmd == "prune-history"
    {
        let keep = n
            .to_str()
            .and_then(|s| s.parse::<i64>().ok())
            .filter(|n| *n >= 0)
            .ok_or("expected nonnegative number of recent changes to keep")?;
        return Ok(Command::Prune(keep));
    }
    if let [arg] = arguments.as_slice() {
        match arg.to_str() {
            Some("storage") => return Ok(Command::Storage),
            Some("collect-uploads") => return Ok(Command::Collect),
            Some("inspect") => return Ok(Command::Inspect),
            _ => {}
        }
    }
    if arguments.first().is_some_and(|a| a == "entry") {
        return Ok(Command::Entry(arguments));
    }
    // Explicit backup paths bypass configuration and never open the default database.
    if arguments
        .first()
        .is_some_and(|argument| argument == "backup")
    {
        return backup::Command::parse(arguments).map(Command::Backup);
    }
    if arguments
        .first()
        .is_some_and(|argument| argument == "probe")
    {
        return crate::modules::probe::Command::parse(arguments).map(Command::Probe);
    }
    Ok(match identity::Command::parse(arguments)? {
        Some(command) => Command::Owner(command),
        None => Command::Serve,
    })
}

pub(super) fn router(
    database: Arc<Database>,
    probe: Arc<crate::modules::probe::ProbeState>,
) -> Router {
    Router::new()
        .merge(crate::modules::finance::http::routes())
        .merge(crate::modules::time::todos::http::routes())
        .merge(crate::modules::time::projects::routes())
        .merge(crate::modules::time::todo_series::http::routes())
        .merge(crate::modules::time::events::routes())
        .merge(crate::modules::time::recurrence::http::routes())
        .merge(assets::routes())
        .merge(crate::core::search::routes(crate::modules::SEARCH_SOURCES))
        .route("/health", get(health))
        .merge(identity::http::routes())
        .merge(sync::http::routes(crate::modules::SYNC_ENTITIES))
        .layer(DefaultBodyLimit::max(32 * 1024))
        .merge(crate::modules::mail::http::routes())
        .merge(crate::modules::material::http::routes())
        .merge(crate::modules::probe::http::routes(probe))
        .layer(middleware::from_fn_with_state(
            Arc::clone(&database),
            upload_admission,
        ))
        .merge(identity::entry::routes())
        .layer(middleware::from_fn_with_state(
            database.clone(),
            identity::entry::gate,
        ))
        .layer(middleware::from_fn(log_server_error))
        .with_state(database)
}

async fn log_server_error(request: Request, next: Next) -> Response {
    // Only the router's static template is safe. Paths and queries may carry credentials.
    let route = request
        .extensions()
        .get::<axum::extract::MatchedPath>()
        .cloned();
    let response = next.run(request).await;
    if response.status().is_server_error() {
        tracing::error!(
            component = "http",
            route = route.as_ref().map_or("unmatched", |p| p.as_str()),
            status = response.status().as_u16(),
            "request failed"
        );
    }
    response
}

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse { status: "ok" })
}

// Reject invalid large uploads before Axum buffers their bodies. The domain
// handler authenticates again in the write transaction after reading the body.
async fn upload_admission(
    State(db): State<Arc<Database>>,
    request: Request,
    next: Next,
) -> Response {
    if request.method() != Method::POST || request.uri().path() != "/materials/blobs" {
        return next.run(request).await;
    }
    let headers = request.headers().clone();
    let credential = match Credential::from_headers(&headers) {
        Ok(credential) => credential,
        Err(error) => return error.into_response(),
    };
    let admission = identity::authorized_read(db, credential, move |_, device| {
        sync::check_generation(&headers, &device)
    })
    .await;
    match admission {
        Ok(()) => next.run(request).await,
        Err(error) => error.into_response(),
    }
}
