//! Assemble static home, shared, and domain asset catalogs once for HTTP routes and the offline shell.
use crate::core::{
    http::{SHARED_ASSETS, StaticAsset, asset, asset_routes, page_asset},
    storage::Database,
};
use crate::modules::{finance, mail, material, time, vault};
use axum::{Router, response::IntoResponse, routing::get};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::sync::Arc;

const HOME_ASSETS: &[StaticAsset] = &[
    ("/assets/domains.js", include_str!("../../web/domains.js")),
    (
        "/assets/home/dashboard.js",
        include_str!("../../web/home/dashboard.js"),
    ),
    ("/", include_str!("../../web/home/index.html")),
    (
        "/assets/home/style.css",
        include_str!("../../web/home/style.css"),
    ),
    (
        "/assets/home/page.js",
        include_str!("../../web/home/page.js"),
    ),
];

const GROUPS: &[&[StaticAsset]] = &[
    HOME_ASSETS,
    SHARED_ASSETS,
    time::page::ASSETS,
    finance::page::ASSETS,
    mail::page::ASSETS,
    material::page::ASSETS,
    vault::page::ASSETS,
];

const WORKER: &str = include_str!("../../web/service-worker.js");

fn files() -> impl Iterator<Item = &'static StaticAsset> {
    GROUPS.iter().flat_map(|group| group.iter())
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
    let manifest = json!({"version":hex(build.finalize().as_slice()),"files":files,"pages":["/","/calendar","/finance","/vault","/mail","/materials"]});
    format!("const SHELL_MANIFEST = {manifest};\n{WORKER}")
}

pub(super) fn routes() -> Router<Arc<Database>> {
    let worker_source = offline_program();
    let router = GROUPS.iter().fold(Router::new(), |router, group| {
        router.merge(asset_routes(group))
    });
    router.route(
        "/service-worker.js",
        get(move || {
            let source = worker_source.clone();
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
