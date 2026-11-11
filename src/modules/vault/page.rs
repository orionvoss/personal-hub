//! Same-service vault page and native module resources.
use crate::core::http::StaticAsset;

pub(crate) const ASSETS: &[StaticAsset] = &[
    ("/vault", include_str!("../../../web/vault/index.html")),
    (
        "/assets/vault/style.css",
        include_str!("../../../web/vault/style.css"),
    ),
    (
        "/assets/vault/page.js",
        include_str!("../../../web/vault/page.js"),
    ),
    (
        "/assets/vault/crypto.js",
        include_str!("../../../web/vault/crypto.js"),
    ),
    (
        "/assets/vault/snapshot.js",
        include_str!("../../../web/vault/snapshot.js"),
    ),
    (
        "/assets/vault/secrets.js",
        include_str!("../../../web/vault/secrets.js"),
    ),
    (
        "/assets/vault/session.js",
        include_str!("../../../web/vault/session.js"),
    ),
    (
        "/assets/vault/drafts.js",
        include_str!("../../../web/vault/drafts.js"),
    ),
    (
        "/assets/vault/entries.js",
        include_str!("../../../web/vault/entries.js"),
    ),
    (
        "/assets/vault/entry-form.js",
        include_str!("../../../web/vault/entry-form.js"),
    ),
    (
        "/assets/vault/entry-lists.js",
        include_str!("../../../web/vault/entry-lists.js"),
    ),
    (
        "/assets/vault/conflicts.js",
        include_str!("../../../web/vault/conflicts.js"),
    ),
];
