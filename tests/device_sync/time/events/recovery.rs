use super::*;
fn history(c: &Connection) -> Vec<Vec<String>> {
    let mut result = todo_history(c);
    for sql in [
        "SELECT json_array(id,version,deleted,data) FROM events ORDER BY id",
        "SELECT json_array(sequence,entity_type,event_id,event_data) FROM sync_changes ORDER BY sequence",
        "SELECT json_array(device_id,request_id,request_json,response_status,response_json) FROM event_requests ORDER BY device_id,request_id",
    ] {
        result.push(sql_rows(c, sql));
    }
    result
}
fn seed_v5(f: &Fixture) -> PathBuf {
    let header = seed_v4(f);
    let c = f.connection();
    c.execute_batch(include_str!("../../../../migrations/0005_time_todos.sql"))
        .unwrap();
    c.execute_batch("PRAGMA user_version=5; INSERT INTO todos VALUES('shared',2,0,'旧待办',1),('todo-gone',2,1,NULL,NULL)").unwrap();
    for (id, version, deleted, title, completed, key, operation) in [
        (
            "shared",
            1,
            false,
            Some("旧待办"),
            Some(false),
            "todo-create",
            r#"{"type":"create","title":"旧待办"}"#,
        ),
        (
            "shared",
            2,
            false,
            Some("旧待办"),
            Some(true),
            "todo-done",
            r#"{"type":"set_completed","completed":true}"#,
        ),
        (
            "todo-gone",
            1,
            false,
            Some("临时待办"),
            Some(false),
            "gone-create",
            r#"{"type":"create","title":"临时待办"}"#,
        ),
        (
            "todo-gone",
            2,
            true,
            None,
            None,
            "gone-delete",
            r#"{"type":"delete"}"#,
        ),
    ] {
        c.execute("INSERT INTO sync_changes(entity_type,todo_id,version,deleted,title,completed,device_id) VALUES('todo',?1,?2,?3,?4,?5,'legacy-A')",(id,version,deleted,title,completed)).unwrap();
        let request = format!(
            r#"{{"request_id":"{key}","todo_id":"{id}","base_version":{},"operation":{operation}}}"#,
            version - 1
        );
        let response = json!({"todo":{"id":id,"version":version,"deleted":deleted,"title":title,"completed":completed},"sequence":c.last_insert_rowid()});
        c.execute(
            "INSERT INTO todo_requests VALUES('legacy-A',?1,?2,200,?3)",
            (key, request, response.to_string()),
        )
        .unwrap();
    }
    c.close().unwrap();
    header
}
mod legacy;
mod restore;
mod validation;
mod wal;
