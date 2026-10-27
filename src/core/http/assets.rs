use axum::response::{IntoResponse, Response};
pub(crate) fn asset(kind: &'static str, body: &'static str) -> Response {
    ([
 ("content-type",kind),("cache-control","no-store"),("x-content-type-options","nosniff"),("referrer-policy","no-referrer"),
 ("content-security-policy","default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"),
 ],body).into_response()
}
