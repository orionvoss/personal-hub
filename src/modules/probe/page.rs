//! Same-service probe page and native module static resources.
use crate::core::http::StaticAsset;

pub(crate) const ASSETS: &[StaticAsset] = &[
    ("/probe", include_str!("../../../web/probe/index.html")),
    (
        "/assets/probe/style.css",
        include_str!("../../../web/probe/style.css"),
    ),
    (
        "/assets/probe/page.js",
        include_str!("../../../web/probe/page.js"),
    ),
    (
        "/assets/probe/overview.js",
        include_str!("../../../web/probe/overview.js"),
    ),
    (
        "/assets/probe/detail.js",
        include_str!("../../../web/probe/detail.js"),
    ),
    (
        "/assets/probe/charts.js",
        include_str!("../../../web/probe/charts.js"),
    ),
    (
        "/assets/probe/compare.js",
        include_str!("../../../web/probe/compare.js"),
    ),
    (
        "/assets/probe/billing.js",
        include_str!("../../../web/probe/billing.js"),
    ),
    (
        "/assets/probe/settings.js",
        include_str!("../../../web/probe/settings.js"),
    ),
    (
        "/assets/probe/dialogs.js",
        include_str!("../../../web/probe/dialogs.js"),
    ),
    (
        "/assets/probe/format.js",
        include_str!("../../../web/probe/format.js"),
    ),
];
