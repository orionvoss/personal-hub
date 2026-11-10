//! Same-service time page and its explicit native module resources.
use crate::core::{http::asset, storage::Database};
use axum::{Router, routing::get};
use std::sync::Arc;
pub(crate) fn routes() -> Router<Arc<Database>> {
    let mut router = Router::new();
    for (path, kind, source) in [
        (
            "/assets/time/projects.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/time/projects.js"),
        ),
        (
            "/calendar",
            "text/html; charset=utf-8",
            include_str!("../../../web/time/index.html"),
        ),
        (
            "/",
            "text/html; charset=utf-8",
            include_str!("../../../web/time/index.html"),
        ),
        (
            "/assets/calendar.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/calendar.js"),
        ),
        (
            "/assets/calendar.css",
            "text/css; charset=utf-8",
            include_str!("../../../web/time/calendar.css"),
        ),
        (
            "/assets/time/calendar.css",
            "text/css; charset=utf-8",
            include_str!("../../../web/time/calendar.css"),
        ),
        (
            "/assets/time/calendar.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/time/calendar.js"),
        ),
        (
            "/assets/time/dates.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/time/dates.js"),
        ),
        (
            "/assets/time/events.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/time/events.js"),
        ),
        (
            "/assets/time/page.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/time/page.js"),
        ),
        (
            "/assets/time/recurrence.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/time/recurrence.js"),
        ),
        (
            "/assets/time/reminders.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/time/reminders.js"),
        ),
        (
            "/assets/time/series.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/time/series.js"),
        ),
        (
            "/assets/time/session.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/time/session.js"),
        ),
        (
            "/assets/time/snapshot.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/time/snapshot.js"),
        ),
        (
            "/assets/time/todos.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/time/todos.js"),
        ),
        (
            "/assets/time/todo-series.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/time/todo-series.js"),
        ),
        (
            "/assets/time/ui.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/time/ui.js"),
        ),
    ] {
        router = router.route(path, get(move || async move { asset(kind, source) }));
    }
    router
}
