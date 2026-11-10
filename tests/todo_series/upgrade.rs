use super::*;

#[test]
fn schema_sixteen_upgrade_preserves_execution_history_and_receipt_bytes() {
    let mut f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    let original = json!({"request_id":"old-create","id":"old","base_version":0,"title":"schema sixteen",
        "completed":true,"completed_at":"2026-11-10T03:00:00Z",
        "plan":{"start_at":"2026-11-10T01:00:00Z","end_at":"2026-11-10T02:00:00Z","time_zone":"UTC"},
        "extra_plans":[{"start_at":"2026-11-10T02:00:00Z","end_at":"2026-11-10T03:00:00Z","time_zone":"UTC"}]});
    let receipt = ok(&f, &s, &a, "POST", "/todos", original.clone());
    let conflict = call(
        &f,
        &s,
        &a,
        "PUT",
        "/todos/old/title",
        Some(&json!({"request_id":"old-conflict","base_version":0,"title":"stale"})),
    );
    assert_eq!(conflict.status, 409);
    s.stop();
    let legacy = f.directory.path().join("schema16.sqlite3");
    schema_sixteen_copy(&f, &legacy);
    f.db = legacy;
    let receipts = f.rows("SELECT json_array(request_json,response_status,response_json,reference_sequence) FROM todo_requests ORDER BY request_id");
    let history = f.rows("SELECT json_array(sequence,todo_id,version,todo_extra_plans,todo_completed_at) FROM sync_changes ORDER BY sequence");
    let generation = f.generation();
    let artifact = f.directory.path().join("schema16-backup");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    let bytes = artifact_bytes(&artifact);
    s = Server::start(&f);
    assert_eq!(f.count("PRAGMA user_version"), 20);
    assert_eq!(f.generation(), generation);
    assert_eq!(f.rows("SELECT json_array(request_json,response_status,response_json,reference_sequence) FROM todo_requests ORDER BY request_id"), receipts);
    assert_eq!(f.rows("SELECT json_array(sequence,todo_id,version,todo_extra_plans,todo_completed_at) FROM sync_changes ORDER BY sequence"), history);
    assert_eq!(ok(&f, &s, &a, "POST", "/todos", original), receipt);
    assert!(receipt["todo"].get("source").is_none());
    assert!(receipt["todo"].get("skipped").is_none());
    let restored = restore_fixture(&artifact, "schema16-restored");
    assert_eq!(restored.count("PRAGMA user_version"), 20);
    assert_eq!(restored.rows("SELECT json_array(request_json,response_status,response_json,reference_sequence) FROM todo_requests ORDER BY request_id"), receipts);
    assert_eq!(artifact_bytes(&artifact), bytes);
    s.stop();
}
