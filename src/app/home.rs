//! Static home page resources.
use crate::core::http::StaticAsset;

pub(crate) const ASSETS: &[StaticAsset] = &[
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
