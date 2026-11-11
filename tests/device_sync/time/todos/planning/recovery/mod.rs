use super::*;
fn history(c: &Connection) -> Vec<Vec<String>> {
    sql_snapshot(
        c,
        &[
            "SELECT json_array(id,version,deleted,title,completed,deadline,plan) FROM todos ORDER BY id",
            "SELECT json_array(sequence,record_id,version,deleted,content,device_id,entity_type,todo_id,title,completed,event_id,event_data,series_id,series_data,deadline,plan) FROM sync_changes ORDER BY sequence",
            "SELECT json_array(device_id,request_id,request_json,response_status,response_json) FROM todo_requests ORDER BY device_id,request_id",
            "SELECT json_array(id,version,deleted,data) FROM events ORDER BY id",
            "SELECT json_array(id,version,deleted,data) FROM calendar_series ORDER BY id",
        ],
    )
}
fn seed_eight(f: &Fixture) -> PathBuf {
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
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/migrations/0008_todo_deadlines.sql"
        )),
    ] {
        c.execute_batch(sql).unwrap();
    }
    c.pragma_update(None, "user_version", 8).unwrap();
    fn save(
        c: &Connection,
        id: &str,
        key: &str,
        version: i64,
        op: &str,
        state: (Option<&str>, Option<bool>, Option<&str>),
    ) {
        let (title, completed, deadline) = state;
        let deleted = title.is_none();
        c.execute("INSERT INTO todos VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO UPDATE SET version=excluded.version,deleted=excluded.deleted,title=excluded.title,completed=excluded.completed,deadline=excluded.deadline",
            (id,version,deleted,title,completed,deadline)).unwrap();
        c.execute("INSERT INTO sync_changes(entity_type,todo_id,version,deleted,title,completed,deadline,device_id) VALUES('todo',?1,?2,?3,?4,?5,?6,'legacy-A')",
            (id,version,deleted,title,completed,deadline)).unwrap();
        let sequence = c.last_insert_rowid();
        let mut snapshot = json!({"id":id,"version":version,"deleted":deleted,"title":title,"completed":completed});
        if let Some(d) = deadline {
            snapshot["deadline"] = serde_json::from_str(d).unwrap();
        }
        let canonical = format!(
            r#"{{"request_id":"{key}","todo_id":"{id}","base_version":{},"operation":{op}}}"#,
            version - 1
        );
        c.execute(
            "INSERT INTO todo_requests VALUES('legacy-A',?1,?2,200,?3)",
            (
                key,
                canonical,
                json!({"todo":snapshot,"sequence":sequence}).to_string(),
            ),
        )
        .unwrap();
    }
    let d = r#"{"type":"date","date":"2026-10-26"}"#;
    let at =
        r#"{"type":"instant","at":"2026-10-26T02:00:00.123456789Z","time_zone":"Asia/Hong_Kong"}"#;
    save(
        &c,
        "live",
        "old-create",
        1,
        &format!(r#"{{"type":"create_with_deadline","title":"old","deadline":{d}}}"#),
        (Some("old"), Some(false), Some(d)),
    );
    save(
        &c,
        "live",
        "old-title",
        2,
        r#"{"type":"set_title","title":"renamed"}"#,
        (Some("renamed"), Some(false), Some(d)),
    );
    save(
        &c,
        "live",
        "old-done",
        3,
        r#"{"type":"set_completed","completed":true}"#,
        (Some("renamed"), Some(true), Some(d)),
    );
    save(
        &c,
        "live",
        "old-point",
        4,
        &format!(r#"{{"type":"set_deadline","deadline":{at}}}"#),
        (Some("renamed"), Some(true), Some(at)),
    );
    save(
        &c,
        "live",
        "old-details",
        5,
        &format!(r#"{{"type":"set_details","title":"details","deadline":{d},"completed":false}}"#),
        (Some("details"), Some(false), Some(d)),
    );
    save(
        &c,
        "clear",
        "clear-create",
        1,
        &format!(r#"{{"type":"create_with_deadline","title":"clear","deadline":{d}}}"#),
        (Some("clear"), Some(false), Some(d)),
    );
    save(
        &c,
        "clear",
        "old-clear",
        2,
        r#"{"type":"set_deadline","deadline":null}"#,
        (Some("clear"), Some(false), None),
    );
    save(
        &c,
        "gone",
        "gone-create",
        1,
        &format!(r#"{{"type":"create_with_deadline","title":"gone","deadline":{d}}}"#),
        (Some("gone"), Some(false), Some(d)),
    );
    save(
        &c,
        "gone",
        "old-delete",
        2,
        r#"{"type":"delete"}"#,
        (None, None, None),
    );
    save(
        &c,
        "plain",
        "plain-create",
        1,
        r#"{"type":"create","title":"plain"}"#,
        (Some("plain"), Some(false), None),
    );
    let current = json!({"id":"live","version":5,"deleted":false,"title":"details","completed":false,"deadline":serde_json::from_str::<Value>(d).unwrap()});
    c.execute("INSERT INTO todo_requests VALUES('legacy-A','old-conflict',?1,409,?2)",
        (r#"{"request_id":"old-conflict","todo_id":"live","base_version":4,"operation":{"type":"set_details","title":"stale","deadline":null,"completed":true}}"#,
        json!({"error":"version_conflict","current":current}).to_string())).unwrap();
    a
}
mod legacy;
mod restore;
mod validation;
