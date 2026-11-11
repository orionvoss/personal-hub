//! Generate the versioned service worker from the shared static resource catalog.
use super::assets;
use crate::core::{http::asset, storage::Database};
use axum::{Router, response::IntoResponse, routing::get};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::sync::Arc;

const WORKER: &str = include_str!("../../web/service-worker.js");

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn program() -> String {
    let mut build = Sha256::new();
    build.update(WORKER.as_bytes());
    // Security-header changes must also invalidate the cached document responses.
    let response = asset("text/html; charset=utf-8", "");
    let mut headers: Vec<_> = response.headers().iter().collect();
    headers.sort_unstable_by_key(|(name, _)| name.as_str());
    for (name, value) in headers {
        build.update(name.as_str().as_bytes());
        build.update([0]);
        build.update(value.as_bytes());
        build.update([0]);
    }
    let files: Vec<_> = assets::files()
        .map(|(path, source)| {
            build.update(path.as_bytes());
            build.update([0]);
            build.update(source.as_bytes());
            build.update([0]);
            json!([path, hex(Sha256::digest(source.as_bytes()).as_slice())])
        })
        .collect();
    let manifest = json!({"version":hex(build.finalize().as_slice()),"files":files,"pages":["/","/calendar","/finance","/vault","/mail","/materials"]});
    format!("const SHELL_MANIFEST = {manifest};\n{WORKER}")
}

pub(super) fn routes() -> Router<Arc<Database>> {
    let source = program();
    Router::new().route(
        "/service-worker.js",
        get(move || {
            let source = source.clone();
            async move {
                let mut headers = asset("text/javascript; charset=utf-8", "")
                    .headers()
                    .clone();
                headers.insert("service-worker-allowed", "/".parse().unwrap());
                (headers, source).into_response()
            }
        }),
    )
}
