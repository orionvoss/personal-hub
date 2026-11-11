//! Deadline acceptance: normal processes, HTTP, independent SQL and strict backups.
use super::*;
use crate::support::calendar_range as query;
fn date(day: &str) -> Value {
    json!({"type":"date","date":day})
}
fn point(at: &str) -> Value {
    json!({"type":"instant","at":at,"time_zone":"Asia/Hong_Kong"})
}
fn create(key: &str, id: &str, deadline: Value) -> Value {
    json!({"request_id":key,"id":id,"base_version":0,"title":"deadline fixture","deadline":deadline})
}
fn change(key: &str, version: i64, deadline: Value) -> Value {
    json!({"request_id":key,"base_version":version,"deadline":deadline})
}
fn todo_ids(r: &Response) -> Vec<String> {
    r.body["todos"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap().to_owned())
        .collect()
}
fn set(f: &Fixture, s: &Server, h: &Path, id: &str, body: &Value) -> Response {
    call(f, s, h, "PUT", &format!("/todos/{id}/deadline"), Some(body))
}

mod concurrency;
mod lifecycle;
mod queries;
mod recovery;
mod validation;
