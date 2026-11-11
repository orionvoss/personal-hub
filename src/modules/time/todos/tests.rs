//! Shared in-memory todo fixtures; behavior tests are grouped by domain contract.
mod deadlines;
mod execution;
mod legacy;
mod planning;
mod recurring_filters;

use super::*;
use rusqlite::Connection;
use serde_json::{Value, json};

fn table() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch("CREATE TABLE todos(id TEXT PRIMARY KEY,version INTEGER,deleted INTEGER,title TEXT,completed INTEGER,deadline TEXT,plan TEXT,relations TEXT,extra_plans TEXT,completed_at TEXT,source TEXT,skipped INTEGER)").unwrap();
    c
}
fn seed(c: &Connection, id: &str, deadline: Option<Value>, completed: bool) {
    c.execute(
        "INSERT INTO todos(id,version,deleted,title,completed,deadline) VALUES(?1,1,0,'test',?2,?3)",
        (id, completed, deadline.map(|v| v.to_string())),
    )
    .unwrap();
}
fn plan_ids(c: &mut Connection, value: Value, at: &str) -> (Vec<String>, Value) {
    let tx = c.transaction().unwrap();
    let reply = queries::list_at(
        &tx,
        serde_json::from_value(value).unwrap(),
        at.parse().unwrap(),
    )
    .ok()
    .unwrap();
    (
        reply.body["todos"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["id"].as_str().unwrap().to_owned())
            .collect(),
        reply.body["reference"].clone(),
    )
}
