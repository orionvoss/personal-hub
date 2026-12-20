//! Assemble static home, shared, and domain asset catalogs once for HTTP routes and the offline shell.
use crate::core::{
    http::{SHARED_ASSETS, StaticAsset, asset_routes, cached_asset, etag_for, page_asset},
    storage::Database,
};
use crate::modules::{finance, mail, material, probe, time, vault};
use axum::{Router, http::HeaderMap, routing::get};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::sync::{Arc, LazyLock};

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
    probe::page::ASSETS,
];

const WORKER: &str = include_str!("../../web/service-worker.js");
const WORKSPACE_HEADER: &str = include_str!("../../web/shared/workspace-header.html");

fn sources() -> impl Iterator<Item = StaticAsset> {
    GROUPS.iter().flat_map(|group| group.iter().copied())
}

static PAGES: LazyLock<Vec<(&'static str, String)>> = LazyLock::new(|| {
    sources()
        .filter(|(path, _)| !path.starts_with("/assets/"))
        .map(|(path, source)| (path, workspace_page(path, source)))
        .collect()
});

fn workspace_page(path: &str, source: &str) -> String {
    let (title, refresh) = match path {
        "/" => ("工作台", "刷新工作台"),
        "/calendar" => ("日程", "刷新数据"),
        "/finance" => ("记账", "刷新数据"),
        "/materials" => ("资料", "刷新资料"),
        "/mail" => ("邮件", "刷新 Hub 数据"),
        "/vault" => ("密码库", "同步密文"),
        "/probe" => ("探针", "刷新数据"),
        _ => unreachable!("workspace page {path}"),
    };
    let (before, after) = source
        .split_once("<!-- workspace-header -->")
        .expect("workspace page header");
    let link = format!("href=\"{path}\" data-workspace-link");
    let header = WORKSPACE_HEADER
        .replacen(&link, &format!("{link} aria-current=\"page\""), 1)
        .replace("{{title}}", title)
        .replace("{{refresh}}", refresh);
    format!("{before}{header}{after}")
}

fn files() -> impl Iterator<Item = StaticAsset> {
    sources()
        .filter(|(path, _)| path.starts_with("/assets/"))
        .chain(PAGES.iter().map(|(path, source)| (*path, source.as_str())))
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
