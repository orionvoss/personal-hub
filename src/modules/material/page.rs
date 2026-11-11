//! Same-service material page and native module resources.
use crate::core::http::StaticAsset;

pub(crate) const ASSETS: &[StaticAsset] = &[
    (
        "/materials",
        include_str!("../../../web/material/index.html"),
    ),
    (
        "/assets/material/style.css",
        include_str!("../../../web/material/style.css"),
    ),
    (
        "/assets/material/page.js",
        include_str!("../../../web/material/page.js"),
    ),
    (
        "/assets/material/snapshot.js",
        include_str!("../../../web/material/snapshot.js"),
    ),
    (
        "/assets/material/session.js",
        include_str!("../../../web/material/session.js"),
    ),
    (
        "/assets/material/editor.js",
        include_str!("../../../web/material/editor.js"),
    ),
    (
        "/assets/material/conflicts.js",
        include_str!("../../../web/material/conflicts.js"),
    ),
    (
        "/assets/material/list.js",
        include_str!("../../../web/material/list.js"),
    ),
];
