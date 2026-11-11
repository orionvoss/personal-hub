use super::*;

#[test]
fn planning_schema_eight_originals_readonly_restore_exact_old_receipts_and_old_details_preserve_new_plan()
 {
    let f = Fixture::new();
    let a = seed_eight(&f);
    let bytes = fs::read(&f.db).unwrap();
    let receipts =
        f.rows("SELECT request_json||response_json FROM todo_requests ORDER BY request_id");
    let artifact = f.directory.path().join("schema-eight");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    assert!(fs::read(&f.db).unwrap() == bytes);
    assert_eq!(f.count("PRAGMA user_version"), 8);
    let original = artifact_bytes(&artifact);
    for i in 0..2 {
        let restored = restore_fixture(&artifact, &format!("restore-{i}"));
        assert_eq!(restored.count("PRAGMA user_version"), 22);
        assert_eq!(
            restored.count("SELECT count(*) FROM todos WHERE plan IS NOT NULL"),
            0
        );
        assert!(
            restored
                .rows("SELECT request_json||response_json FROM todo_requests ORDER BY request_id")
                == receipts
        );
        let h = restored.add("new");
        let mut s = Server::start(&restored);
        let mut t = Terminal::new(&restored, &s, h.clone());
        t.sync(&restored, &s);
        assert!(t.item("todo", "live").get("plan").is_none());
        assert!(t.item("todo", "clear").get("deadline").is_none());
        assert_eq!(t.item("todo", "gone")["deleted"], true);
        assert_eq!(
            set(
                &restored,
                &s,
                &h,
                "live",
                &change("new-plan", 5, date("2026-10-27"))
            )
            .status,
            200
        );
        s.stop();
        assert_no_pending(&restored);
    }
    let mut s = Server::start(&f);
    assert_eq!(f.count("PRAGMA user_version"), 22);
    f.reauthorize_mock(&a);
    let old = json!({"request_id":"old-details","base_version":4,"title":"details","deadline":{"type":"date","date":"2026-10-26"},"completed":false});
    let stale = json!({"request_id":"old-conflict","base_version":4,"title":"stale","deadline":null,"completed":true});
    let success = call(&f, &s, &a, "PUT", "/todos/live", Some(&old));
    assert_eq!(success.status, 200);
    let conflict = call(&f, &s, &a, "PUT", "/todos/live", Some(&stale));
    assert_eq!(conflict.status, 409);
    let planned = set(
        &f,
        &s,
        &a,
        "live",
        &change("new-plan", 5, date("2026-10-28")),
    );
    assert_eq!(planned.status, 200);
    let next_old = json!({"request_id":"new-old-details","base_version":6,"title":"old form","deadline":null,"completed":true});
    let edited = call(&f, &s, &a, "PUT", "/todos/live", Some(&next_old));
    assert_eq!(edited.status, 200);
    assert!(
        edited.body["todo"]["plan"] == planned.body["todo"]["plan"]
            && edited.body["todo"].get("deadline").is_none()
    );
    let pid = s.pid;
    s.stop();
    let mut next = Server::start(&f);
    assert_ne!(next.pid, pid);
    assert!(call(&f, &next, &a, "PUT", "/todos/live", Some(&old)).body == success.body);
    assert!(call(&f, &next, &a, "PUT", "/todos/live", Some(&stale)).body == conflict.body);
    assert!(
        success.body["todo"].get("plan").is_none()
            && conflict.body["current"].get("plan").is_none()
    );
    assert!(call(&f, &next, &a, "PUT", "/todos/live", Some(&next_old)).body == edited.body);
    assert!(f.rows("SELECT request_json||response_json FROM todo_requests WHERE request_id LIKE 'old-%' OR request_id IN ('clear-create','gone-create','plain-create') ORDER BY request_id")
        ==receipts); // Only new requests are added; old stored bytes remain identical.
    let fresh = f.directory.path().join("fresh");
    backup_ok(&f, "create", &f.db, Some(&fresh));
    backup_ok(&f, "check", &fresh, None);
    assert!(artifact_bytes(&artifact) == original);
    next.stop();
}
#[test]
fn planning_real_migration_nine_failure_after_first_alter_is_atomic() {
    let f = Fixture::new();
    seed_eight(&f);
    // External fixture column collides with migration's second ALTER, after the first succeeds.
    f.connection()
        .execute_batch("ALTER TABLE sync_changes ADD COLUMN plan TEXT")
        .unwrap();
    let bytes = fs::read(&f.db).unwrap();
    let schema = f.rows("SELECT sql FROM sqlite_schema WHERE sql IS NOT NULL ORDER BY name");
    let output = f.admin(&["owner", "status"]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("migration 0009_todo_planning (version 9) failed")
    );
    assert_eq!(f.count("PRAGMA user_version"), 8);
    assert!(fs::read(&f.db).unwrap() == bytes);
    assert!(f.rows("SELECT sql FROM sqlite_schema WHERE sql IS NOT NULL ORDER BY name") == schema);
    assert_eq!(
        f.count("SELECT count(*) FROM pragma_table_info('todos') WHERE name='plan'"),
        0
    );
    assert!(!f.directory.path().join("fail.header").exists());
}
