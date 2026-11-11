use super::*;
use rmcp::model::ProtocolVersion;
mod account;
mod byte_pages;
mod failures;
mod finance;
mod https;
mod journal;
mod lifecycle;
mod mail;
mod material;
mod recovery;
mod time;
mod vault;

fn event(title: &str) -> Value {
    json!({"title":title,"description":"private-body-marker","location":"地点","time":{"type":"timed","start_at":"2024-11-03T05:30:00.000000001Z","end_at":"2024-11-03T06:30:00.000000002Z","time_zone":"America/New_York"}})
}
fn rule() -> Value {
    json!({"frequency":"monthly","interval":1,"weekdays":[],"ending":{"type":"count","count":5}})
}
fn terms(day: u32) -> Value {
    json!({"name":"账单","day":day,"kind":"expense","currency":"CNY","endpoint":"cny","amount":"0.00000001","category":"周期","note":"private-body-marker","included_in_budget":true})
}
fn transaction(amount: &str) -> Value {
    json!({"kind":"expense","date":"2024-01-01","minute":"23:59","from":{"endpoint":"cny","amount":amount},"to":null,"category":"分类","note":"private-body-marker","included_in_budget":true})
}
async fn wallet(m: &Mcp) {
    m.ok("account_create",json!({"request_id":"wallet","id":"wallet","base_version":0,"confirm":true,"data":{"name":"账户","currencies":[{"id":"cny","currency":"CNY","initial":"100","start_date":"0001-01-01"},{"id":"usd","currency":"USD","initial":"10","start_date":"0001-01-01"}]}})).await;
}
