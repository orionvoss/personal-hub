//! SQL capture is shared; version-specific queries remain explicit at their call sites.
use super::*;

pub(crate) fn sql_rows(connection: &Connection, sql: &str) -> Vec<String> {
    connection
        .prepare(sql)
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}
pub(crate) fn sql_snapshot(connection: &Connection, queries: &[&str]) -> Vec<Vec<String>> {
    queries
        .iter()
        .map(|sql| sql_rows(connection, sql))
        .collect()
}
pub(crate) fn historical_state(connection: &Connection) -> Vec<Vec<String>> {
    sql_snapshot(
        connection,
        &[
            "SELECT json_array(id,value,revision) FROM _storage_probe ORDER BY id",
            "SELECT json_array(id,version,deleted,content) FROM sync_records ORDER BY id",
            "SELECT json_array(sequence,record_id,version,deleted,content,device_id) FROM sync_changes ORDER BY sequence",
            "SELECT json_array(device_id,request_id,request_json,response_status,response_json) FROM sync_requests ORDER BY device_id,request_id",
            "SELECT json_array(name,seq) FROM sqlite_sequence ORDER BY name",
        ],
    )
}
pub(crate) fn todo_history(connection: &Connection) -> Vec<Vec<String>> {
    let mut history = historical_state(connection);
    for sql in [
        "SELECT json_array(id,version,deleted,title,completed) FROM todos ORDER BY id",
        "SELECT json_array(sequence,entity_type,todo_id,title,completed) FROM sync_changes ORDER BY sequence",
        "SELECT json_array(device_id,request_id,request_json,response_status,response_json) FROM todo_requests ORDER BY device_id,request_id",
    ] {
        history.push(sql_rows(connection, sql));
    }
    history
}
