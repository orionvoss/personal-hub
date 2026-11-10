//! Finite static shell inventory. No request-dependent or authenticated response belongs here.
use crate::core::{http::asset, storage::Database};
use axum::{Router, response::IntoResponse, routing::get};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::sync::Arc;

const WORKER: &str = include_str!("../../web/service-worker.js");
const FILES: &[(&str, &str)] = &[
    ("/", include_str!("../../web/time/index.html")),
    ("/calendar", include_str!("../../web/time/index.html")),
    ("/finance", include_str!("../../web/finance/index.html")),
    (
        "/assets/calendar.css",
        include_str!("../../web/time/calendar.css"),
    ),
    (
        "/assets/finance.css",
        include_str!("../../web/finance/finance.css"),
    ),
    ("/assets/calendar.js", include_str!("../../web/calendar.js")),
    ("/assets/finance.js", include_str!("../../web/finance.js")),
    (
        "/assets/finance-snapshot.js",
        include_str!("../../web/finance-snapshot.js"),
    ),
    (
        "/assets/shared/access.css",
        include_str!("../../web/shared/access.css"),
    ),
    (
        "/assets/shared/access.js",
        include_str!("../../web/shared/access.js"),
    ),
    (
        "/assets/shared/conflicts.js",
        include_str!("../../web/shared/conflicts.js"),
    ),
    (
        "/assets/shared/dom.js",
        include_str!("../../web/shared/dom.js"),
    ),
    (
        "/assets/shared/requests.js",
        include_str!("../../web/shared/requests.js"),
    ),
    (
        "/assets/shared/sync.js",
        include_str!("../../web/shared/sync.js"),
    ),
    (
        "/assets/shared/service-worker.js",
        include_str!("../../web/shared/service-worker.js"),
    ),
    (
        "/assets/shared/drafts.js",
        include_str!("../../web/shared/drafts.js"),
    ),
    (
        "/assets/shared/offline.js",
        include_str!("../../web/shared/offline.js"),
    ),
    (
        "/assets/shared/offline.css",
        include_str!("../../web/shared/offline.css"),
    ),
    (
        "/assets/time/calendar.css",
        include_str!("../../web/time/calendar.css"),
    ),
    (
        "/assets/time/calendar.js",
        include_str!("../../web/time/calendar.js"),
    ),
    (
        "/assets/time/dates.js",
        include_str!("../../web/time/dates.js"),
    ),
    (
        "/assets/time/drafts.js",
        include_str!("../../web/time/drafts.js"),
    ),
    (
        "/assets/time/events.js",
        include_str!("../../web/time/events.js"),
    ),
    (
        "/assets/time/page.js",
        include_str!("../../web/time/page.js"),
    ),
    (
        "/assets/time/projects.js",
        include_str!("../../web/time/projects.js"),
    ),
    (
        "/assets/time/recurrence.js",
        include_str!("../../web/time/recurrence.js"),
    ),
    (
        "/assets/time/reminders.js",
        include_str!("../../web/time/reminders.js"),
    ),
    (
        "/assets/time/series.js",
        include_str!("../../web/time/series.js"),
    ),
    (
        "/assets/time/session.js",
        include_str!("../../web/time/session.js"),
    ),
    (
        "/assets/time/snapshot.js",
        include_str!("../../web/time/snapshot.js"),
    ),
    (
        "/assets/time/todo-series.js",
        include_str!("../../web/time/todo-series.js"),
    ),
    (
        "/assets/time/todos.js",
        include_str!("../../web/time/todos.js"),
    ),
    ("/assets/time/ui.js", include_str!("../../web/time/ui.js")),
    (
        "/assets/finance/accounts.js",
        include_str!("../../web/finance/accounts.js"),
    ),
    (
        "/assets/finance/bills/periods.js",
        include_str!("../../web/finance/bills/periods.js"),
    ),
    (
        "/assets/finance/bills/plans.js",
        include_str!("../../web/finance/bills/plans.js"),
    ),
    (
        "/assets/finance/budgets.js",
        include_str!("../../web/finance/budgets.js"),
    ),
    (
        "/assets/finance/editor.js",
        include_str!("../../web/finance/editor.js"),
    ),
    (
        "/assets/finance/finance.css",
        include_str!("../../web/finance/finance.css"),
    ),
    (
        "/assets/finance/forms.js",
        include_str!("../../web/finance/forms.js"),
    ),
    (
        "/assets/finance/page.js",
        include_str!("../../web/finance/page.js"),
    ),
    (
        "/assets/finance/presentation.js",
        include_str!("../../web/finance/presentation.js"),
    ),
    (
        "/assets/finance/session.js",
        include_str!("../../web/finance/session.js"),
    ),
    (
        "/assets/finance/snapshot.js",
        include_str!("../../web/finance/snapshot.js"),
    ),
    (
        "/assets/finance/transactions.js",
        include_str!("../../web/finance/transactions.js"),
    ),
    (
        "/assets/finance/ui.js",
        include_str!("../../web/finance/ui.js"),
    ),
];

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
    let files: Vec<_> = FILES
        .iter()
        .map(|(path, source)| {
            build.update(path.as_bytes());
            build.update([0]);
            build.update(source.as_bytes());
            build.update([0]);
            json!([path, hex(Sha256::digest(source.as_bytes()).as_slice())])
        })
        .collect();
    let manifest = json!({"version":hex(build.finalize().as_slice()),"files":files,"pages":["/","/calendar","/finance"]});
    format!("const SHELL_MANIFEST = {manifest};\n{WORKER}")
}

pub(super) fn routes() -> Router<Arc<Database>> {
    let source = program();
    let mut router = Router::new().route(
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
    );
    for &(path, source) in FILES.iter().filter(|(path, _)| {
        matches!(
            *path,
            "/assets/shared/service-worker.js"
                | "/assets/shared/drafts.js"
                | "/assets/time/drafts.js"
                | "/assets/shared/offline.js"
                | "/assets/shared/offline.css"
        )
    }) {
        let mime = if path.ends_with(".css") {
            "text/css; charset=utf-8"
        } else {
            "text/javascript; charset=utf-8"
        };
        router = router.route(path, get(move || async move { asset(mime, source) }));
    }
    router
}
