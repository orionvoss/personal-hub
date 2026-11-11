//! Same-service mail page and native module resources.
use crate::core::http::StaticAsset;

pub(crate) const ASSETS: &[StaticAsset] = &[
    ("/mail", include_str!("../../../web/mail/index.html")),
    (
        "/assets/mail/style.css",
        include_str!("../../../web/mail/style.css"),
    ),
    (
        "/assets/mail/page.js",
        include_str!("../../../web/mail/page.js"),
    ),
    (
        "/assets/mail/reference.js",
        include_str!("../../../web/mail/reference.js"),
    ),
    (
        "/assets/mail/snapshot.js",
        include_str!("../../../web/mail/snapshot.js"),
    ),
    (
        "/assets/mail/session.js",
        include_str!("../../../web/mail/session.js"),
    ),
    (
        "/assets/mail/accounts.js",
        include_str!("../../../web/mail/accounts.js"),
    ),
    (
        "/assets/mail/messages.js",
        include_str!("../../../web/mail/messages.js"),
    ),
    (
        "/assets/mail/content.js",
        include_str!("../../../web/mail/content.js"),
    ),
    (
        "/assets/mail/fields.js",
        include_str!("../../../web/mail/fields.js"),
    ),
    (
        "/assets/mail/local-editor.js",
        include_str!("../../../web/mail/local-editor.js"),
    ),
    (
        "/assets/mail/compose.js",
        include_str!("../../../web/mail/compose.js"),
    ),
    (
        "/assets/mail/outbox.js",
        include_str!("../../../web/mail/outbox.js"),
    ),
    (
        "/assets/mail/conflicts.js",
        include_str!("../../../web/mail/conflicts.js"),
    ),
];
