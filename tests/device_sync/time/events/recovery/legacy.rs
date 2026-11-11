use super::*;

#[test]
fn calendar_schema_five_legacy_backup_is_strictly_checked_read_only_and_privately_upgraded() {
    let f = Fixture::new();
    let header = seed_v5(&f);
    let source = fs::read(&f.db).unwrap();
    let retained = todo_history(&f.connection());
    let old = f.generation();
    let artifact = f.directory.path().join("schema-five");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    let bytes = artifact_bytes(&artifact);
    let manifest: Value = serde_json::from_slice(&bytes[1]).unwrap();
    assert_eq!(manifest["schema_version"], 5);
    backup_ok(&f, "check", &artifact, None);
    assert!(fs::read(&f.db).unwrap() == source && artifact_bytes(&artifact) == bytes);
    let r = restore_fixture(&artifact, "restored");
    let r2 = restore_fixture(&artifact, "restored");
    for restored in [&r, &r2] {
        assert_eq!(restored.count("PRAGMA user_version"), 20);
        assert_eq!(restored.count("SELECT count(*) FROM events"), 0);
        assert!(todo_history(&restored.connection()) == retained);
    }
    assert!(r.generation() != old && r.generation() != r2.generation());
    let mut s = Server::start(&r);
    assert_eq!(call(&r, &s, &header, "GET", "/todos", None).status, 401);
    let a = r.add("new-A");
    let b = r.add("new-B");
    let mut ca = Terminal::new(&r, &s, a.clone());
    let mut cb = Terminal::new(&r, &s, b.clone());
    assert_eq!(
        post(&r, &s, &a, &create("early", "early", standard())).body["error"],
        "baseline_required"
    );
    ca.sync(&r, &s);
    cb.sync(&r, &s);
    assert!(ca.state == cb.state);
    assert_eq!(ca.item("todo", "shared")["completed"], true);
    assert_eq!(ca.item("todo", "todo-gone")["deleted"], true);
    assert_eq!(ca.item("record", "gone")["deleted"], true);
    assert_eq!(
        post(&r, &s, &a, &create("first", "shared", standard())).status,
        200
    );
    cb.sync(&r, &s);
    assert_eq!(cb.item("event", "shared")["version"], 1);
    s.stop();
    assert!(fs::read(&f.db).unwrap() == source && artifact_bytes(&artifact) == bytes);
    let bad = f.directory.path().join("inconsistent-schema-five");
    fs::create_dir(&bad).unwrap();
    copy_artifact_files(&artifact, &bad);
    let c = Connection::open(bad.join("database.sqlite3")).unwrap();
    c.execute("UPDATE todos SET completed=0 WHERE id='shared'", [])
        .unwrap();
    c.close().unwrap();
    rehash_artifact(&bad);
    let corrupted = artifact_bytes(&bad);
    assert_eq!(
        backup_command(&f, "check", &bad, None)
            .output()
            .unwrap()
            .status
            .code(),
        Some(1)
    );
    let bad_target = f.directory.path().join("rejected-old5");
    assert_eq!(
        backup_command(&f, "restore", &bad, Some(&bad_target))
            .output()
            .unwrap()
            .status
            .code(),
        Some(1)
    );
    assert!(!bad_target.exists() && artifact_bytes(&bad) == corrupted);
    // A normal startup also preserves old credentials, history and canonical receipts.
    let mut upgraded = Server::start(&f);
    f.reauthorize_mock(&header);
    assert!(f.generation() == old && todo_history(&f.connection()) == retained);
    let replay = push(
        &f,
        &upgraded,
        &header,
        &put("create-live", "live", 0, "version one"),
    );
    assert_eq!(replay.status, 200);
    let done = call(
        &f,
        &upgraded,
        &header,
        "PUT",
        "/todos/shared/completion",
        Some(&json!({"request_id":"todo-done","base_version":1,"completed":true})),
    );
    assert_eq!(done.status, 200);
    assert_eq!(done.body["todo"]["version"], 2);
    assert_eq!(f.count("SELECT count(*) FROM events"), 0);
    upgraded.stop();
    println!(
        "PASS schema-5 legacy: original bytes unchanged; strict old schema/business validation; private upgrade twice; record/todo histories and idempotency preserved; empty event baseline"
    );
}
#[test]
fn calendar_migration_six_failure_after_log_copy_rolls_back_all_pending_schema_changes() {
    let f = Fixture::new();
    let _header = seed_v5(&f);
    f.connection().execute_batch("CREATE TABLE event_requests(keep TEXT); INSERT INTO event_requests VALUES('owned fixture')").unwrap();
    let before = fs::read(&f.db).unwrap();
    let schema = f.rows("SELECT coalesce(sql,'') FROM sqlite_schema ORDER BY name");
    let state = todo_history(&f.connection());
    let old = f.generation();
    let output = f.command().output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(
        log.contains("migration 0006_calendar_events (version 6) failed")
            && !log.contains("HTTP server listening")
    );
    assert!(
        fs::read(&f.db).unwrap() == before
            && f.rows("SELECT coalesce(sql,'') FROM sqlite_schema ORDER BY name") == schema
            && todo_history(&f.connection()) == state
            && f.generation() == old
    );
    assert_eq!(f.count("PRAGMA user_version"), 5);
    assert_eq!(
        f.count("SELECT count(*) FROM sqlite_schema WHERE name='events'"),
        0
    );
    f.connection()
        .execute_batch("DROP TABLE event_requests")
        .unwrap();
    let mut s = Server::start(&f);
    assert_eq!(f.count("PRAGMA user_version"), 20);
    assert!(todo_history(&f.connection()) == state);
    s.stop();
}
#[test]
fn calendar_pending_five_and_six_fail_as_one_transaction_from_version_four() {
    let f = Fixture::new();
    let _header = seed_v4(&f);
    f.connection().execute_batch("CREATE TABLE event_requests(keep TEXT); INSERT INTO event_requests VALUES('owned fixture')").unwrap();
    let bytes = fs::read(&f.db).unwrap();
    let history = crate::support::historical_state(&f.connection());
    let schema = f.rows("SELECT coalesce(sql,'') FROM sqlite_schema ORDER BY name");
    let output = f.command().output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("migration 0006_calendar_events (version 6) failed")
    );
    assert_eq!(f.count("PRAGMA user_version"), 4);
    assert_eq!(
        f.count("SELECT count(*) FROM sqlite_schema WHERE name IN ('todos','events')"),
        0
    );
    assert!(
        fs::read(&f.db).unwrap() == bytes
            && f.rows("SELECT coalesce(sql,'') FROM sqlite_schema ORDER BY name") == schema
    );
    assert!(crate::support::historical_state(&f.connection()) == history);
    f.connection()
        .execute_batch("DROP TABLE event_requests")
        .unwrap();
    let mut s = Server::start(&f);
    assert_eq!(f.count("PRAGMA user_version"), 20);
    s.stop();
}
