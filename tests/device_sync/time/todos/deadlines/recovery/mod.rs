use super::*;
fn history(c: &Connection) -> Vec<Vec<String>> {
    sql_snapshot(
        c,
        &[
            "SELECT json_array(id,version,deleted,title,completed,deadline) FROM todos ORDER BY id",
            "SELECT json_array(sequence,record_id,version,deleted,content,device_id,entity_type,todo_id,title,completed,event_id,event_data,series_id,series_data,deadline) FROM sync_changes ORDER BY sequence",
            "SELECT json_array(device_id,request_id,request_json,response_status,response_json) FROM todo_requests ORDER BY device_id,request_id",
            "SELECT json_array(id,version,deleted,data) FROM events ORDER BY id",
            "SELECT json_array(id,version,deleted,data) FROM calendar_series ORDER BY id",
        ],
    )
}
fn seed_seven(f: &Fixture) -> PathBuf {
    let a = seed_v4(f);
    let c = f.connection();
    for sql in [
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/migrations/0005_time_todos.sql"
        )),
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/migrations/0006_calendar_events.sql"
        )),
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/migrations/0007_recurring_events.sql"
        )),
    ] {
        c.execute_batch(sql).unwrap();
    }
    c.execute_batch(
        "PRAGMA user_version=7; INSERT INTO todos VALUES('legacy-todo',1,0,'legacy',0)",
    )
    .unwrap();
    c.execute("INSERT INTO sync_changes(entity_type,todo_id,version,deleted,title,completed,device_id) VALUES('todo','legacy-todo',1,0,'legacy',0,'legacy-A')",[]).unwrap();
    let seq = c.last_insert_rowid();
    let snapshot =
        json!({"id":"legacy-todo","version":1,"deleted":false,"title":"legacy","completed":false});
    let canonical = r#"{"request_id":"old-create","todo_id":"legacy-todo","base_version":0,"operation":{"type":"create","title":"legacy"}}"#;
    c.execute(
        "INSERT INTO todo_requests VALUES('legacy-A','old-create',?1,200,?2)",
        (
            canonical,
            json!({"todo":snapshot,"sequence":seq}).to_string(),
        ),
    )
    .unwrap();
    let canonical = r#"{"request_id":"old-conflict","todo_id":"legacy-todo","base_version":0,"operation":{"type":"set_title","title":"stale"}}"#;
    c.execute(
        "INSERT INTO todo_requests VALUES('legacy-A','old-conflict',?1,409,?2)",
        (
            canonical,
            json!({"error":"version_conflict","current":snapshot}).to_string(),
        ),
    )
    .unwrap();
    // Persist real schema-7 event/series successes and a stale historical
    // conflict, including a cancellation, before the deadline migration exists.
    let event_data = r#"{"title":"legacy-calendar","description":null,"location":null,"time":{"type":"all_day","start_date":"2026-10-26","end_date":"2026-10-27"}}"#;
    let rule =
        r#"{"frequency":"daily","interval":1,"weekdays":[],"ending":{"type":"count","count":3}}"#;
    c.execute(
        "INSERT INTO events VALUES('old-event',1,0,?1)",
        [event_data],
    )
    .unwrap();
    c.execute("INSERT INTO sync_changes(entity_type,event_id,version,deleted,event_data,device_id) VALUES('event','old-event',1,0,?1,'legacy-A')",[event_data]).unwrap();
    let event: Value = serde_json::from_str(event_data).unwrap();
    let snapshot = json!({"id":"old-event","version":1,"deleted":false,"data":event});
    let canonical = format!(
        r#"{{"request_id":"old-event","event_id":"old-event","base_version":0,"operation":{{"type":"create","data":{event_data}}}}}"#
    );
    c.execute(
        "INSERT INTO event_requests VALUES('legacy-A','old-event',?1,200,?2)",
        (
            canonical,
            json!({"event":snapshot,"sequence":c.last_insert_rowid()}).to_string(),
        ),
    )
    .unwrap();
    for version in 1..=2 {
        let exceptions = if version == 1 {
            "[]"
        } else {
            r#"[{"position":1,"cancelled":true,"data":null}]"#
        };
        let aggregate =
            format!(r#"{{"event":{event_data},"rule":{rule},"exceptions":{exceptions}}}"#);
        let key = if version == 1 {
            "old-series"
        } else {
            "old-cancel"
        };
        let operation = if version == 1 {
            format!(r#"{{"type":"create","event":{event_data},"rule":{rule}}}"#)
        } else {
            r#"{"type":"cancel_instance","position":1}"#.to_owned()
        };
        c.execute("INSERT INTO calendar_series VALUES('old-series',?1,0,?2) ON CONFLICT(id) DO UPDATE SET version=excluded.version,data=excluded.data",(version,&aggregate)).unwrap();
        c.execute("INSERT INTO sync_changes(entity_type,series_id,version,deleted,series_data,device_id) VALUES('series','old-series',?1,0,?2,'legacy-A')",(version,&aggregate)).unwrap();
        let snapshot = json!({"id":"old-series","version":version,"deleted":false,"data":serde_json::from_str::<Value>(&aggregate).unwrap()});
        let canonical = format!(
            r#"{{"request_id":"{key}","series_id":"old-series","base_version":{},"operation":{operation}}}"#,
            version - 1
        );
        c.execute(
            "INSERT INTO series_requests VALUES('legacy-A',?1,?2,200,?3)",
            (
                key,
                canonical,
                json!({"series":snapshot,"sequence":c.last_insert_rowid()}).to_string(),
            ),
        )
        .unwrap();
        if version == 1 {
            let canonical = r#"{"request_id":"old-series-conflict","series_id":"old-series","base_version":0,"operation":{"type":"delete"}}"#;
            c.execute(
                "INSERT INTO series_requests VALUES('legacy-A','old-series-conflict',?1,409,?2)",
                (
                    canonical,
                    json!({"error":"version_conflict","current":snapshot}).to_string(),
                ),
            )
            .unwrap();
        }
    }
    a
}
mod legacy;
mod restore;
mod validation;
