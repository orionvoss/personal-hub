//! Common static responses, shared browser asset catalog, and routing; domain catalogs live beside their modules.
use crate::core::storage::Database;
use axum::{
    Router,
    http::{
        HeaderMap, HeaderValue, StatusCode,
        header::{CACHE_CONTROL, ETAG, IF_NONE_MATCH, VARY},
    },
    response::{IntoResponse, Response},
    routing::get,
};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub(crate) type StaticAsset = (&'static str, &'static str);

pub(crate) const ASSETS: &[StaticAsset] = &[
    (
        "/assets/shared/basecoat-1.1.0.min.css",
        include_str!("../../../web/shared/basecoat-1.1.0.min.css"),
    ),
    (
        "/assets/shared/workspace.css",
        include_str!("../../../web/shared/workspace.css"),
    ),
    (
        "/assets/shared/date-picker.js",
        include_str!("../../../web/shared/date-picker.js"),
    ),
    (
        "/assets/shared/date-picker.css",
        include_str!("../../../web/shared/date-picker.css"),
    ),
    (
        "/assets/shared/shell.js",
        include_str!("../../../web/shared/shell.js"),
    ),
    (
        "/assets/shared/workspace.js",
        include_str!("../../../web/shared/workspace.js"),
    ),
    (
        "/assets/shared/theme-init.js",
        include_str!("../../../web/shared/theme-init.js"),
    ),
    (
        "/assets/shared/search.js",
        include_str!("../../../web/shared/search.js"),
    ),
    (
        "/assets/shared/preferences.js",
        include_str!("../../../web/shared/preferences.js"),
    ),
    (
        "/assets/shared/references.js",
        include_str!("../../../web/shared/references.js"),
    ),
    (
        "/assets/shared/access.css",
        include_str!("../../../web/shared/access.css"),
    ),
    (
        "/assets/shared/hub-key.js",
        include_str!("../../../web/shared/hub-key.js"),
    ),
    (
        "/assets/shared/vault-handoff.js",
        include_str!("../../../web/shared/vault-handoff.js"),
    ),
    (
        "/assets/shared/access.js",
        include_str!("../../../web/shared/access.js"),
    ),
    (
        "/assets/shared/conflicts.js",
        include_str!("../../../web/shared/conflicts.js"),
    ),
    (
        "/assets/shared/dom.js",
        include_str!("../../../web/shared/dom.js"),
    ),
    (
        "/assets/shared/requests.js",
        include_str!("../../../web/shared/requests.js"),
    ),
    (
        "/assets/shared/sync.js",
        include_str!("../../../web/shared/sync.js"),
    ),
    (
        "/assets/shared/service-worker.js",
        include_str!("../../../web/shared/service-worker.js"),
    ),
    (
        "/assets/shared/drafts.js",
        include_str!("../../../web/shared/drafts.js"),
    ),
    (
        "/assets/shared/offline.js",
        include_str!("../../../web/shared/offline.js"),
    ),
    (
        "/assets/shared/offline.css",
        include_str!("../../../web/shared/offline.css"),
    ),
];

pub(crate) fn asset(kind: &'static str, body: &'static str) -> Response {
    ([
        ("content-type", kind),
        ("cache-control", "no-store"),
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "no-referrer"),
        ("content-security-policy", "default-src 'none'; script-src 'self'; worker-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"),
    ], body).into_response()
}

pub(crate) fn etag_for(body: &str) -> String {
    let digest = Sha256::digest(body.as_bytes());
    let mut out = String::with_capacity(34);
    out.push('"');
    for byte in &digest[..16] {
        use std::fmt::Write;
        let _ = write!(out, "{byte:02x}");
    }
    out.push('"');
    out
}

pub(crate) fn etag_matches(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get_all(IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .any(|candidate| {
            candidate == "*" || candidate == etag || candidate.strip_prefix("W/") == Some(etag)
        })
}

pub(crate) fn cached_asset(
    headers: &HeaderMap,
    kind: &'static str,
    body: &'static str,
    etag: &str,
) -> Response {
    let mut response = if etag_matches(headers, etag) {
        (StatusCode::NOT_MODIFIED, asset(kind, "")).into_response()
    } else {
        asset(kind, body)
    };
    let resp_headers = response.headers_mut();
    resp_headers.insert(CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
    resp_headers.insert(VARY, HeaderValue::from_static("cookie"));
    if let Ok(value) = HeaderValue::from_str(etag) {
        resp_headers.insert(ETAG, value);
    }
    response
}

pub(crate) fn page_asset(path: &str, body: &'static str) -> Response {
    let mut response = asset("text/html; charset=utf-8", body);
    if path == "/mail" {
        let policy = response
            .headers_mut()
            .get_mut(axum::http::header::CONTENT_SECURITY_POLICY)
            .expect("static asset policy");
        *policy = format!(
            "{}; frame-src 'self'",
            policy.to_str().expect("ASCII policy")
        )
        .parse()
        .expect("static mail policy");
    }
    response
}

pub(crate) fn asset_routes(files: impl IntoIterator<Item = StaticAsset>) -> Router<Arc<Database>> {
    let mut router = Router::new();
    for (path, source) in files {
        let kind = if path.ends_with(".css") {
            "text/css; charset=utf-8"
        } else if path.ends_with(".js") {
            "text/javascript; charset=utf-8"
        } else {
            router = router.route(path, get(move || async move { page_asset(path, source) }));
            continue;
        };
        let etag: Arc<str> = Arc::from(etag_for(source));
        router = router.route(
            path,
            get(move |headers: HeaderMap| {
                let etag = Arc::clone(&etag);
                async move { cached_asset(&headers, kind, source, &etag) }
            }),
        );
    }
    router
}
