//! Single-plan acceptance through normal processes, HTTP and independent SQL.
use super::*;
use crate::support::calendar_range as query;
fn interval(start: &str, end: &str, zone: &str) -> Value {
    json!({"start_at":start,"end_at":end,"time_zone":zone})
}
fn date(day: &str) -> Value {
    interval(
        &format!("{day}T09:00:00.123456789Z"),
        &format!("{day}T10:00:00.987654321Z"),
        "UTC",
    )
}
fn point(at: &str) -> Value {
    let start = chrono::DateTime::parse_from_rfc3339(at).unwrap();
    let end = start + chrono::Duration::hours(1);
    interval(
        at,
        &end.to_rfc3339_opts(chrono::SecondsFormat::Nanos, false),
        "Asia/Hong_Kong",
    )
}
fn create(key: &str, id: &str, plan: Value) -> Value {
    json!({"request_id":key,"id":id,"base_version":0,"title":"planning fixture","deadline":{"type":"date","date":"2026-10-26"},"plan":plan})
}
fn change(key: &str, version: i64, plan: Value) -> Value {
    json!({"request_id":key,"base_version":version,"plan":plan})
}
fn set(f: &Fixture, s: &Server, h: &Path, id: &str, body: &Value) -> Response {
    call(f, s, h, "PUT", &format!("/todos/{id}/plan"), Some(body))
}
fn projection_ids(r: &Response, key: &str) -> Vec<String> {
    r.body[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap().to_owned())
        .collect()
}
mod concurrency;
mod lifecycle;
mod queries;
mod recovery;
mod validation;
