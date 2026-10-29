//! Recurrence acceptance uses real processes, HTTP and independent SQL only.
use super::super::*;
pub(super) use crate::support::calendar_range as query;
pub(super) fn data(start: &str, end: &str) -> Value {
    json!({"title":"recurrence fixture","description":null,"location":null,"time":{"type":"all_day","start_date":start,"end_date":end}})
}
pub(super) fn rule(frequency: &str, interval: u32, ending: Value) -> Value {
    json!({"frequency":frequency,"interval":interval,"weekdays":[],"ending":ending})
}
pub(super) fn standard() -> Value {
    data("2026-10-25", "2026-10-26")
}
pub(super) fn daily() -> Value {
    rule("daily", 1, json!({"type":"count","count":5}))
}
pub(super) fn create(key: &str, id: &str, event: Value, rule: Value) -> Value {
    json!({"request_id":key,"id":id,"base_version":0,"data":event,"rule":rule})
}
pub(super) fn replace(key: &str, version: i64, event: Value, rule: Value) -> Value {
    json!({"request_id":key,"base_version":version,"data":event,"rule":rule})
}
pub(super) fn instance(key: &str, version: i64, event: Value) -> Value {
    json!({"request_id":key,"base_version":version,"data":event})
}
pub(super) fn remove(key: &str, version: i64) -> Value {
    json!({"request_id":key,"base_version":version})
}
pub(super) fn post(f: &Fixture, s: &Server, h: &Path, body: &Value) -> Response {
    call(f, s, h, "POST", "/event-series", Some(body))
}
pub(super) fn positions(r: &Response) -> Vec<u64> {
    r.body["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["position"].as_u64().unwrap())
        .collect()
}
