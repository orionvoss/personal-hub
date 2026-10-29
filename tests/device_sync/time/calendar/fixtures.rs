//! Calendar completion: real processes, strict queries and atomic series restoration.
use super::super::*;

pub(super) fn data(title: &str, date: &str) -> Value {
    json!({"title":title,"description":null,"location":null,
        "time":{"type":"all_day","start_date":date,"end_date":format!("{}-{:02}",&date[..7],date[8..].parse::<u32>().unwrap()+1)}})
}
pub(super) fn rule(count: u32) -> Value {
    json!({"frequency":"daily","interval":1,"weekdays":[],"ending":{"type":"count","count":count}})
}
pub(super) fn series(f: &Fixture, s: &Server, h: &Path, id: &str, count: u32) -> Response {
    call(
        f,
        s,
        h,
        "POST",
        "/event-series",
        Some(&json!({"request_id":id,"id":id,"base_version":0,
        "data":data("Default Needle","2026-10-25"),"rule":rule(count)})),
    )
}
pub(super) fn op(key: &str, version: i64) -> Value {
    json!({"request_id":key,"base_version":version})
}
pub(super) fn restore(
    f: &Fixture,
    s: &Server,
    h: &Path,
    id: &str,
    pos: u32,
    body: &Value,
) -> Response {
    call(
        f,
        s,
        h,
        "POST",
        &format!("/event-series/{id}/instances/{pos}/restore"),
        Some(body),
    )
}
pub(super) fn query(f: &Fixture, s: &Server, h: &Path, extra: &str) -> Response {
    call(
        f,
        s,
        h,
        "GET",
        &format!("/events?start_date=2026-10-25&end_date=2026-10-30&time_zone=UTC{extra}"),
        None,
    )
}
pub(super) fn encode(text: &str) -> String {
    text.bytes().map(|b| format!("%{b:02X}")).collect()
}
pub(super) fn ids(body: &Value, key: &str) -> Vec<String> {
    body[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap().to_owned())
        .collect()
}
