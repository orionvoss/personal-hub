//! Common static responses and routing; domain catalogs live beside their modules.
use crate::core::storage::Database;
use axum::{
    Router,
    response::{IntoResponse, Response},
    routing::get,
};
use std::sync::Arc;

pub(crate) type StaticAsset = (&'static str, &'static str);

pub(crate) fn asset(kind: &'static str, body: &'static str) -> Response {
    ([
        ("content-type", kind),
        ("cache-control", "no-store"),
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "no-referrer"),
        ("content-security-policy", "default-src 'none'; script-src 'self'; worker-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"),
    ], body).into_response()
}

pub(crate) fn asset_routes(files: &'static [StaticAsset]) -> Router<Arc<Database>> {
    let mut router = Router::new();
    for &(path, source) in files {
        let kind = if path.ends_with(".css") {
            "text/css; charset=utf-8"
        } else if path.ends_with(".js") {
            "text/javascript; charset=utf-8"
        } else {
            "text/html; charset=utf-8"
        };
        router = router.route(path, get(move || async move { asset(kind, source) }));
    }
    router
}
