//! Calendar acceptance uses only private fixtures, real HTTP and independent SQL.
use super::super::*;
pub(super) use crate::support::calendar_range as query;
pub(super) fn timed(start: &str, end: &str, zone: &str) -> Value {
    json!({"type":"timed","start_at":start,"end_at":end,"time_zone":zone})
}
pub(super) fn all_day(start: &str, end: &str) -> Value {
    json!({"type":"all_day","start_date":start,"end_date":end})
}
pub(super) fn data(time: Value) -> Value {
    json!({"title":"模拟日历 🦀","description":"非敏感夹具\nsecond line","location":"测试地点","time":time})
}
pub(super) fn standard() -> Value {
    data(timed(
        "2026-10-24T23:30:00+08:00",
        "2026-10-25T01:30:00+08:00",
        "Asia/Hong_Kong",
    ))
}
pub(super) fn create(key: &str, id: &str, data: Value) -> Value {
    json!({"request_id":key,"id":id,"base_version":0,"data":data})
}
pub(super) fn replace(key: &str, version: i64, data: Value) -> Value {
    json!({"request_id":key,"base_version":version,"data":data})
}
pub(super) fn remove(key: &str, version: i64) -> Value {
    json!({"request_id":key,"base_version":version})
}
pub(super) fn post(f: &Fixture, s: &Server, h: &Path, body: &Value) -> Response {
    call(f, s, h, "POST", "/events", Some(body))
}
pub(super) fn edit(f: &Fixture, s: &Server, h: &Path, id: &str, body: &Value) -> Response {
    call(f, s, h, "PUT", &format!("/events/{id}"), Some(body))
}
pub(super) fn drop_event(f: &Fixture, s: &Server, h: &Path, id: &str, body: &Value) -> Response {
    call(f, s, h, "DELETE", &format!("/events/{id}"), Some(body))
}
pub(super) fn ids(r: &Response) -> Vec<&str> {
    r.body["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap())
        .collect()
}
