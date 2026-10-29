//! Formal todo acceptance: real HTTP, independent SQL and actual process restarts.
use super::super::*;

pub(super) fn create(key: &str, id: &str, title: &str) -> Value {
    json!({"request_id":key, "id":id, "base_version":0, "title":title})
}
pub(super) fn title(key: &str, base: i64, title: &str) -> Value {
    json!({"request_id":key, "base_version":base, "title":title})
}
pub(super) fn completed(key: &str, base: i64, value: bool) -> Value {
    json!({"request_id":key, "base_version":base, "completed":value})
}
pub(super) fn remove(key: &str, base: i64) -> Value {
    json!({"request_id":key, "base_version":base})
}
pub(super) fn post(f: &Fixture, s: &Server, h: &Path, body: &Value) -> Response {
    call(f, s, h, "POST", "/todos", Some(body))
}
pub(super) fn edit(f: &Fixture, s: &Server, h: &Path, id: &str, body: &Value) -> Response {
    call(f, s, h, "PUT", &format!("/todos/{id}/title"), Some(body))
}
pub(super) fn complete(f: &Fixture, s: &Server, h: &Path, id: &str, body: &Value) -> Response {
    call(
        f,
        s,
        h,
        "PUT",
        &format!("/todos/{id}/completion"),
        Some(body),
    )
}
pub(super) fn drop_todo(f: &Fixture, s: &Server, h: &Path, id: &str, body: &Value) -> Response {
    call(f, s, h, "DELETE", &format!("/todos/{id}"), Some(body))
}
