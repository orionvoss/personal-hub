//! Same-service schedule page and native module resources.
use crate::core::http::StaticAsset;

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

pub(crate) const ASSETS: &[StaticAsset] = &[
    (
        "/assets/time/preferences.js",
        include_str!("../../../web/time/preferences.js"),
    ),
    (
        "/assets/time/workspace.js",
        include_str!("../../../web/time/workspace.js"),
    ),
    ("/calendar", CALENDAR_HTML),
    ("/assets/calendar.css", CALENDAR_CSS),
    (
        "/assets/calendar.js",
        include_str!("../../../web/calendar.js"),
    ),
    ("/assets/time/calendar.css", CALENDAR_CSS),
    (
        "/assets/time/calendar.js",
        include_str!("../../../web/time/calendar.js"),
    ),
    (
        "/assets/time/calendar-view.js",
        include_str!("../../../web/time/calendar-view.js"),
    ),
    (
        "/assets/time/conflict-data.js",
        include_str!("../../../web/time/conflict-data.js"),
    ),
    (
        "/assets/time/dates.js",
        include_str!("../../../web/time/dates.js"),
    ),
    (
        "/assets/time/drafts.js",
        include_str!("../../../web/time/drafts.js"),
    ),
    (
        "/assets/time/events.js",
        include_str!("../../../web/time/events.js"),
    ),
    (
        "/assets/time/page.js",
        include_str!("../../../web/time/page.js"),
    ),
    (
        "/assets/time/projects.js",
        include_str!("../../../web/time/projects.js"),
    ),
    (
        "/assets/time/recurrence.js",
        include_str!("../../../web/time/recurrence.js"),
    ),
    (
        "/assets/time/reminders.js",
        include_str!("../../../web/time/reminders.js"),
    ),
    (
        "/assets/time/series.js",
        include_str!("../../../web/time/series.js"),
    ),
    (
        "/assets/time/session.js",
        include_str!("../../../web/time/session.js"),
    ),
    (
        "/assets/time/snapshot.js",
        include_str!("../../../web/time/snapshot.js"),
    ),
    (
        "/assets/time/todo-series.js",
        include_str!("../../../web/time/todo-series.js"),
    ),
    (
        "/assets/time/todos.js",
        include_str!("../../../web/time/todos.js"),
    ),
    (
        "/assets/time/todos/display.js",
        include_str!("../../../web/time/todos/display.js"),
    ),
    (
        "/assets/time/todos/editor.js",
        include_str!("../../../web/time/todos/editor.js"),
    ),
    (
        "/assets/time/todos/schedule.js",
        include_str!("../../../web/time/todos/schedule.js"),
    ),
    (
        "/assets/time/todos/quick.js",
        include_str!("../../../web/time/todos/quick.js"),
    ),
    (
        "/assets/time/ui.js",
        include_str!("../../../web/time/ui.js"),
    ),
];
