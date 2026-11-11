//! Same-service finance page and its explicit native module resources.
use crate::core::{http::asset, storage::Database};
use axum::{Router, routing::get};
use std::sync::Arc;
pub(crate) fn routes() -> Router<Arc<Database>> {
    let mut router = Router::new();
    for (path, kind, source) in [
        (
            "/finance",
            "text/html; charset=utf-8",
            include_str!("../../../web/finance/index.html"),
        ),
        (
            "/assets/finance.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/finance.js"),
        ),
        (
            "/assets/finance.css",
            "text/css; charset=utf-8",
            include_str!("../../../web/finance/finance.css"),
        ),
        (
            "/assets/finance/finance.css",
            "text/css; charset=utf-8",
            include_str!("../../../web/finance/finance.css"),
        ),
        (
            "/assets/finance-snapshot.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/finance-snapshot.js"),
        ),
        (
            "/assets/finance/accounts.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/finance/accounts.js"),
        ),
        (
            "/assets/finance/bills/periods.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/finance/bills/periods.js"),
        ),
        (
            "/assets/finance/bills/plans.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/finance/bills/plans.js"),
        ),
        (
            "/assets/finance/budgets.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/finance/budgets.js"),
        ),
        (
            "/assets/finance/editor.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/finance/editor.js"),
        ),
        (
            "/assets/finance/forms.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/finance/forms.js"),
        ),
        (
            "/assets/finance/page.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/finance/page.js"),
        ),
        (
            "/assets/finance/reference.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/finance/reference.js"),
        ),
        (
            "/assets/finance/presentation.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/finance/presentation.js"),
        ),
        (
            "/assets/finance/session.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/finance/session.js"),
        ),
        (
            "/assets/finance/snapshot.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/finance/snapshot.js"),
        ),
        (
            "/assets/finance/transactions.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/finance/transactions.js"),
        ),
        (
            "/assets/finance/ui.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/finance/ui.js"),
        ),
    ] {
        router = router.route(path, get(move || async move { asset(kind, source) }));
    }
    router
}
