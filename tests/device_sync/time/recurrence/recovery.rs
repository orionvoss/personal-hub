use super::*;
fn series_history(c: &Connection) -> Vec<Vec<String>> {
    sql_snapshot(
        c,
        &[
            "SELECT json_array(id,version,deleted,data) FROM calendar_series ORDER BY id",
            "SELECT json_array(sequence,entity_type,series_id,series_data) FROM sync_changes ORDER BY sequence",
            "SELECT json_array(device_id,request_id,request_json,response_status,response_json) FROM series_requests ORDER BY device_id,request_id",
        ],
    )
}
fn seed_v6(f: &Fixture) -> (PathBuf, String, String) {
    let header = seed_v4(f);
    let c = f.connection();
    c.execute_batch(include_str!("../../../../migrations/0005_time_todos.sql"))
        .unwrap();
    c.execute_batch(include_str!(
        "../../../../migrations/0006_calendar_events.sql"
    ))
    .unwrap();
    c.execute_batch("PRAGMA user_version=6").unwrap();
    let old_data = json!({"title":"legacy event","description":null,"location":null,"time":{"type":"all_day","start_date":"2026-10-25","end_date":"2026-10-26"}});
    let first=r#"{"request_id":"legacy-event-create","event_id":"legacy-event","base_version":0,"operation":{"type":"create","data":{"title":"legacy event","description":null,"location":null,"time":{"type":"all_day","start_date":"2026-10-25","end_date":"2026-10-26"}}}}"#.to_owned();
    c.execute(
        "INSERT INTO events VALUES('legacy-event',1,0,?1)",
        [old_data.to_string()],
    )
    .unwrap();
    c.execute("INSERT INTO sync_changes(entity_type,event_id,version,deleted,event_data,device_id) VALUES('event','legacy-event',1,0,?1,'legacy-A')",[old_data.to_string()]).unwrap();
    let seq = c.last_insert_rowid();
    let event = json!({"id":"legacy-event","version":1,"deleted":false,"data":old_data});
    c.execute(
        "INSERT INTO event_requests VALUES('legacy-A','legacy-event-create',?1,200,?2)",
        (&first, json!({"event":event,"sequence":seq}).to_string()),
    )
    .unwrap();
    let conflict=r#"{"request_id":"legacy-event-conflict","event_id":"legacy-event","base_version":0,"operation":{"type":"replace","data":{"title":"legacy event","description":null,"location":null,"time":{"type":"all_day","start_date":"2026-10-25","end_date":"2026-10-26"}}}}"#.to_owned();
    c.execute(
        "INSERT INTO event_requests VALUES('legacy-A','legacy-event-conflict',?1,409,?2)",
        (
            &conflict,
            json!({"error":"version_conflict","current":event}).to_string(),
        ),
    )
    .unwrap();
    (header, first, conflict)
}
mod legacy;
mod restore;
mod validation;
