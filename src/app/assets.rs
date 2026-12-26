//! Single catalog for workbench routes and the offline shell.
use crate::core::{
    http::{SHARED_ASSETS, StaticAsset, asset_routes, cached_asset, etag_for, page_asset},
    storage::Database,
};
use axum::{Router, http::HeaderMap, routing::get};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::sync::{Arc, LazyLock};

include!(concat!(env!("OUT_DIR"), "/frontend_assets.rs"));

const PAGES: &[StaticAsset] = &[
    ("/", FRONTEND_INDEX_HTML),
    ("/materials", FRONTEND_INDEX_HTML),
    ("/finance", FRONTEND_INDEX_HTML),
    ("/calendar", FRONTEND_INDEX_HTML),
    ("/mail", FRONTEND_INDEX_HTML),
    ("/probe", FRONTEND_INDEX_HTML),
];

const WORKER: &str = include_str!("../../web/service-worker.js");

fn files() -> impl Iterator<Item = StaticAsset> {
    PAGES
        .iter()
        .chain(FRONTEND_ASSETS)
        .chain(SHARED_ASSETS)
        .copied()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn offline_program() -> String {
    let mut build = Sha256::new();
    build.update(WORKER.as_bytes());
    let files: Vec<_> = files()
        .map(|(path, source)| {
            build.update(path.as_bytes());
            build.update([0]);
            build.update(source.as_bytes());
            build.update([0]);
            // Headers are part of the cached document's security policy.
            if !path.starts_with("/assets/") {
                let response = page_asset(path, "");
                let mut headers: Vec<_> = response.headers().iter().collect();
                headers.sort_unstable_by_key(|(name, _)| name.as_str());
                for (name, value) in headers {
                    build.update(name.as_str().as_bytes());
                    build.update([0]);
                    build.update(value.as_bytes());
                    build.update([0]);
                }
            }
            json!([path, hex(Sha256::digest(source.as_bytes()).as_slice())])
        })
        .collect();
    let pages: Vec<_> = PAGES.iter().map(|(path, _)| *path).collect();
    let manifest = json!({"version":hex(build.finalize().as_slice()),"files":files,"pages":pages});
    format!("const SHELL_MANIFEST = {manifest};\n{WORKER}")
}

static WORKER_PROGRAM: LazyLock<(String, String)> = LazyLock::new(|| {
    let source = offline_program();
    let etag = etag_for(&source);
    (source, etag)
});

pub(super) fn routes() -> Router<Arc<Database>> {
    asset_routes(files()).route(
        "/service-worker.js",
        get(|headers: HeaderMap| async move {
            let (source, etag) = &*WORKER_PROGRAM;
            let mut response =
                cached_asset(&headers, "text/javascript; charset=utf-8", source, etag);
            response
                .headers_mut()
                .insert("service-worker-allowed", "/".parse().unwrap());
            response
        }),
    )
}
