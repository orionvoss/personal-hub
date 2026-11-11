//! Same-service time page and its explicit native module resources.
use crate::core::{http::asset, storage::Database};
use axum::{Router, routing::get};
use std::sync::Arc;

// Source fragments remain one HTML response with no client-side template loading.
pub(crate) const CALENDAR_HTML: &str = concat!(
    include_str!("../../../web/time/templates/source/page.html"),
    include_str!("../../../web/time/templates/source/project-dialog.html"),
    include_str!("../../../web/time/templates/source/event-dialog.html"),
    include_str!("../../../web/time/templates/source/todo-dialog.html"),
    include_str!("../../../web/time/templates/source/todo-repeat-dialog.html"),
    include_str!("../../../web/time/templates/source/todo-occurrence-dialog.html"),
    include_str!("../../../web/time/templates/source/series-dialog.html"),
    include_str!("../../../web/time/templates/source/end.html"),
);

// Preserve one stylesheet request and the original cascade order for both public CSS URLs.
pub(crate) const CALENDAR_CSS: &str = concat!(
    include_str!("../../../web/time/styles/source/base.css"),
    include_str!("../../../web/time/styles/source/calendar.css"),
    include_str!("../../../web/time/styles/source/task-list.css"),
    include_str!("../../../web/time/styles/source/forms.css"),
    include_str!("../../../web/time/styles/source/responsive.css"),
    include_str!("../../../web/time/styles/source/recurrence.css"),
    include_str!("../../../web/time/styles/source/task-editor.css"),
    include_str!("../../../web/time/styles/source/calendar-filters.css"),
    include_str!("../../../web/time/styles/source/projects.css"),
);

pub(crate) fn routes() -> Router<Arc<Database>> {
    let mut router = Router::new();
    for (path, kind, source) in [
        (
            "/assets/time/projects.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/time/projects.js"),
        ),
        ("/calendar", "text/html; charset=utf-8", CALENDAR_HTML),
        (
            "/assets/calendar.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/calendar.js"),
        ),
        (
            "/assets/calendar.css",
            "text/css; charset=utf-8",
            CALENDAR_CSS,
        ),
        (
            "/assets/time/calendar.css",
            "text/css; charset=utf-8",
            CALENDAR_CSS,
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
            "/assets/time/todos/display.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/time/todos/display.js"),
        ),
        (
            "/assets/time/todos/editor.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/time/todos/editor.js"),
        ),
        (
            "/assets/time/todos/schedule.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../web/time/todos/schedule.js"),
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
