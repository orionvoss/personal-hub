use axum::response::{IntoResponse, Response};
pub(crate) fn asset(kind: &'static str, body: &'static str) -> Response {
    ([
 ("content-type",kind),("cache-control","no-store"),("x-content-type-options","nosniff"),("referrer-policy","no-referrer"),
 ("content-security-policy","default-src 'none'; script-src 'self'; worker-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"),
 ],body).into_response()
}

// Shared primitives and the finite typed-sync adapter. Business assets stay with their domain.
pub(crate) fn routes() -> axum::Router<std::sync::Arc<crate::core::storage::Database>> {
    let mut router = axum::Router::new();
    router = router.route(
        "/assets/shared/access.css",
        axum::routing::get(|| async {
            asset(
                "text/css; charset=utf-8",
                include_str!("../../../web/shared/access.css"),
            )
        }),
    );
    for (path, source) in [
        (
            "/assets/shared/access.js",
            include_str!("../../../web/shared/access.js"),
        ),
        (
            "/assets/shared/conflicts.js",
            include_str!("../../../web/shared/conflicts.js"),
        ),
        (
            "/assets/shared/dom.js",
            include_str!("../../../web/shared/dom.js"),
        ),
        (
            "/assets/shared/requests.js",
            include_str!("../../../web/shared/requests.js"),
        ),
        (
            "/assets/shared/sync.js",
            include_str!("../../../web/shared/sync.js"),
        ),
    ] {
        router = router.route(
            path,
            axum::routing::get(
                move || async move { asset("text/javascript; charset=utf-8", source) },
            ),
        );
    }
    router
}
