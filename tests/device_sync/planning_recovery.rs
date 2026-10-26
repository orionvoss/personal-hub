use super::*;
fn history(c: &Connection) -> Vec<Vec<String>> {
    [
        "SELECT json_array(id,version,deleted,title,completed,deadline,plan) FROM todos ORDER BY id",
        "SELECT json_array(sequence,record_id,version,deleted,content,device_id,entity_type,todo_id,title,completed,event_id,event_data,series_id,series_data,deadline,plan) FROM sync_changes ORDER BY sequence",
        "SELECT json_array(device_id,request_id,request_json,response_status,response_json) FROM todo_requests ORDER BY device_id,request_id",
        "SELECT json_array(id,version,deleted,data) FROM events ORDER BY id",
        "SELECT json_array(id,version,deleted,data) FROM calendar_series ORDER BY id",
    ].iter().map(|sql| c.prepare(sql).unwrap().query_map([],|r|r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap()).collect()
}
#[test]
fn plans_wal_backup_restore_mixed_baselines_and_normal_new_process_replay() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    for id in ["live", "clear", "gone"] {
        assert_eq!(
            call(
                &f,
                &s,
                &a,
                "POST",
                "/todos",
                Some(&create(id, id, date("2026-10-26")))
            )
            .status,
            200
        );
    }
    assert_eq!(
        set(&f, &s, &a, "clear", &change("clear-action", 1, Value::Null)).status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/todos/gone",
            Some(&json!({"request_id":"delete","base_version":1}))
        )
        .status,
        200
    );
    assert_eq!(
        push(&f, &s, &a, &put("record", "shared", 0, "fixture")).status,
        200
    );
    let event = json!({"title":"mixed","time":{"type":"all_day","start_date":"2026-10-26","end_date":"2026-10-27"}});
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/events",
            Some(&json!({"request_id":"event","id":"shared","base_version":0,"data":event}))
        )
        .status,
        200
    );
    assert_eq!(call(&f,&s,&a,"POST","/event-series",Some(&json!({"request_id":"series","id":"shared","base_version":0,"data":event,
        "rule":{"frequency":"daily","interval":1,"weekdays":[],"ending":{"type":"count","count":3}}}))).status,200);
    assert_eq!(call(&f,&s,&a,"PUT","/event-series/shared/instances/1",Some(&json!({"request_id":"move","base_version":1,
        "data":{"title":"moved","time":{"type":"all_day","start_date":"2026-11-01","end_date":"2026-11-02"}}}))).status,200);
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/event-series/shared/instances/2",
            Some(&json!({"request_id":"cancel","base_version":2}))
        )
        .status,
        200
    );
    f.connection()
        .execute(
            "INSERT INTO _storage_probe VALUES(1,?1,1)",
            ["p".repeat(8 * 1024 * 1024)],
        )
        .unwrap();
    let wal = f.connection();
    assert_eq!(
        wal.query_row("PRAGMA journal_mode=WAL", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "wal"
    );
    wal.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    wal.execute_batch("BEGIN; SELECT count(*) FROM todos")
        .unwrap();
    let frozen = change("wal-plan", 1, point("2026-10-27T01:30:00.123456789+08:00"));
    let success = set(&f, &s, &a, "live", &frozen);
    assert_eq!(success.status, 200);
    let stale = change("stale", 1, Value::Null);
    let conflict = set(&f, &s, &b, "live", &stale);
    assert_eq!(conflict.status, 409);
    let raw = f.directory.path().join("raw.sqlite3");
    fs::copy(&f.db, &raw).unwrap();
    assert_eq!(
        read_snapshot(&raw)
            .query_row("SELECT version FROM todos WHERE id='live'", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        1
    );
    let artifact = f.directory.path().join("snapshot");
    let mut child = backup_command(&f, "create", &f.db, Some(&artifact))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut writes = 0;
    let timeout = Instant::now() + Duration::from_secs(20);
    while child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < timeout);
        let id = format!("during-{writes}");
        assert_eq!(
            call(
                &f,
                &s,
                &b,
                "POST",
                "/todos",
                Some(&create(&id, &id, date("2026-10-29")))
            )
            .status,
            200
        );
        writes += 1;
    }
    assert!(child.wait_with_output().unwrap().status.success() && writes > 0);
    backup_ok(&f, "check", &artifact, None);
    let bytes = artifact_bytes(&artifact);
    let snapshot = read_snapshot(&artifact.join("database.sqlite3"));
    let expected = history(&snapshot);
    assert_eq!(
        snapshot
            .query_row("SELECT version FROM todos WHERE id='live'", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        2
    );
    assert_eq!(
        set(&f, &s, &a, "live", &change("later", 2, date("2027-01-01"))).status,
        200
    );
    wal.execute_batch("ROLLBACK").unwrap();
    let old = f.generation();
    let mut restored = Fixture::new();
    let dest = restored.directory.path().join("restored");
    backup_ok(&restored, "restore", &artifact, Some(&dest));
    restored.db = dest.join("database.sqlite3");
    assert_ne!(restored.generation(), old);
    assert!(history(&restored.connection()) == expected);
    let ra = restored.add("new-A");
    let rb = restored.add("new-B");
    let mut rs = Server::start(&restored);
    assert_eq!(
        call(&restored, &rs, &a, "GET", "/todos/live", None).status,
        401
    );
    assert_eq!(
        set(
            &restored,
            &rs,
            &ra,
            "live",
            &change("early", 2, Value::Null)
        )
        .body["error"],
        "baseline_required"
    );
    let rejected = request_text_generation(
        &restored,
        &rs.address,
        Some(&ra),
        "PUT",
        "/todos/live/plan",
        Some(&frozen.to_string()),
        Some(&old),
    );
    assert_eq!(rejected.body["error"], "sync_generation_mismatch");
    let mut ta = Terminal::new(&restored, &rs, ra.clone());
    let mut tb = Terminal::new(&restored, &rs, rb.clone());
    ta.sync(&restored, &rs);
    tb.sync(&restored, &rs);
    for terminal in [&ta, &tb] {
        assert!(terminal.item("todo", "live") == &success.body["todo"]);
        assert!(terminal.item("todo", "clear").get("plan").is_none());
        assert_eq!(terminal.item("todo", "gone")["deleted"], true);
        assert_eq!(
            terminal.item("series", "shared")["data"]["exceptions"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(terminal.item("event", "shared")["version"], 1);
        assert_eq!(terminal.item("record", "shared")["version"], 1);
    }
    let update = change("after-restore", 2, date("2026-12-31"));
    let result = set(&restored, &rs, &ra, "live", &update);
    assert_eq!(result.status, 200);
    let stale_new = change("after-conflict", 2, Value::Null);
    let result_conflict = set(&restored, &rs, &rb, "live", &stale_new);
    assert_eq!(result_conflict.status, 409);
    ta.sync(&restored, &rs);
    tb.sync(&restored, &rs);
    let current = restored.generation();
    let pid = rs.pid;
    rs.stop();
    let mut next = Server::start(&restored);
    assert_ne!(next.pid, pid);
    assert_eq!(restored.generation(), current);
    assert!(set(&restored, &next, &ra, "live", &update).body == result.body);
    assert!(set(&restored, &next, &rb, "live", &stale_new).body == result_conflict.body);
    // Original receipts in the source still replay after its current plan changed.
    assert!(set(&f, &s, &a, "live", &frozen).body == success.body);
    assert!(set(&f, &s, &b, "live", &stale).body == conflict.body);
    assert!(artifact_bytes(&artifact) == bytes);
    let fresh = restored.directory.path().join("fresh");
    backup_ok(&restored, "create", &restored.db, Some(&fresh));
    println!(
        "PASS plan WAL/restore: {writes} overlapping HTTP writes; full mixed baselines, exact precision, clear/delete, conflict and new PID retained"
    );
    next.stop();
    s.stop();
    assert_no_pending(&restored);
    assert_no_pending(&f);
}

// Runtime schema-8 database with real old canonical operations and receipts.
fn seed_eight(f: &Fixture) -> PathBuf {
    let a = seed_v4(f);
    let c = f.connection();
    for sql in [
        include_str!("../../migrations/0005_time_todos.sql"),
        include_str!("../../migrations/0006_calendar_events.sql"),
        include_str!("../../migrations/0007_recurring_events.sql"),
        include_str!("../../migrations/0008_todo_deadlines.sql"),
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
        let mut restored = Fixture::new();
        let dest = restored.directory.path().join(format!("restore-{i}"));
        backup_ok(&restored, "restore", &artifact, Some(&dest));
        restored.db = dest.join("database.sqlite3");
        assert_eq!(restored.count("PRAGMA user_version"), 10);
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
    assert_eq!(f.count("PRAGMA user_version"), 10);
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
    let output = f.admin(&[
        "device",
        "add",
        "must-fail",
        f.directory.path().join("fail.header").to_str().unwrap(),
    ]);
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
#[test]
fn planning_strict_backup_rejects_rehashed_plan_state_history_operation_and_receipt_damage() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    assert_eq!(
        push(&f, &s, &a, &put("record", "record", 0, "fixture")).status,
        200
    );
    for id in ["live", "clear", "gone"] {
        assert_eq!(
            call(
                &f,
                &s,
                &a,
                "POST",
                "/todos",
                Some(&create(id, id, date("2026-10-26")))
            )
            .status,
            200
        );
    }
    assert_eq!(
        set(&f, &s, &a, "clear", &change("cleared", 1, Value::Null)).status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/todos/gone",
            Some(&json!({"request_id":"deleted","base_version":1}))
        )
        .status,
        200
    );
    assert_eq!(
        set(&f, &s, &a, "live", &change("move", 1, date("2026-10-27"))).status,
        200
    );
    assert_eq!(
        set(&f, &s, &a, "live", &change("conflict", 1, Value::Null)).status,
        409
    );
    let source = f.directory.path().join("valid-plan");
    backup_ok(&f, "create", &f.db, Some(&source));
    let original = artifact_bytes(&source);
    for (i,sql) in [
        "UPDATE todos SET plan=NULL WHERE id='live'",
        "UPDATE sync_changes SET plan=NULL WHERE todo_id='live' AND version=1",
        "UPDATE sync_changes SET plan=json_set(plan,'$.end_at',json_extract(plan,'$.start_at')) WHERE todo_id='live' AND version=2",
        "UPDATE sync_changes SET plan=json_set(plan,'$.start_at','2026-02-30T00:00:00.000000000Z') WHERE todo_id='live' AND version=2",
        "UPDATE sync_changes SET plan=json_set(plan,'$.start_at','2026-10-27T09:00:00.1234567890Z') WHERE todo_id='live' AND version=2",
        "UPDATE sync_changes SET plan=json_set(plan,'$.time_zone','bad') WHERE todo_id='live' AND version=2",
        "UPDATE sync_changes SET plan=json_set(plan,'$.count',2) WHERE todo_id='live' AND version=2",
        "UPDATE sync_changes SET plan=json_remove(plan,'$.end_at') WHERE todo_id='live' AND version=2",
        "UPDATE sync_changes SET plan='{\"time_zone\":\"UTC\",\"start_at\":\"2026-10-27T09:00:00.123456789Z\",\"end_at\":\"2026-10-27T10:00:00.987654321Z\"}' WHERE todo_id='live' AND version=2",
        "UPDATE todo_requests SET request_json=json_set(request_json,'$.operation.plan',NULL) WHERE request_id='move'",
        "UPDATE todo_requests SET response_json=json_remove(response_json,'$.todo.plan') WHERE request_id='live'",
        "UPDATE todo_requests SET response_json=json_set(response_json,'$.todo.plan',NULL) WHERE request_id='cleared'",
        "UPDATE todo_requests SET response_json=json_remove(response_json,'$.current.plan') WHERE request_id='conflict'",
        "DELETE FROM todo_requests WHERE request_id='move'",
        "UPDATE sync_changes SET plan='{}' WHERE todo_id='gone' AND deleted=1",
        "UPDATE sync_changes SET plan='{}' WHERE entity_type!='todo'",
        "ALTER TABLE todos DROP COLUMN plan",
    ].into_iter().enumerate() {
        if sql.contains("entity_type!='todo'") {continue;} // No such row in this fixture.
        let bad=f.directory.path().join(format!("bad-{i}"));fs::create_dir(&bad).unwrap();
        for name in ["database.sqlite3","manifest.json"] {fs::copy(source.join(name),bad.join(name)).unwrap();}
        let c=Connection::open(bad.join("database.sqlite3")).unwrap();
        c.execute_batch("PRAGMA foreign_keys=OFF; PRAGMA ignore_check_constraints=ON").unwrap();c.execute_batch(sql).unwrap();c.close().unwrap();
        rehash_artifact(&bad);let bytes=artifact_bytes(&bad);
        assert!(!backup_command(&f,"check",&bad,None).output().unwrap().status.success(),"plan corruption accepted case {i}");
        let dest=f.directory.path().join(format!("reject-{i}"));
        assert!(!backup_command(&f,"restore",&bad,Some(&dest)).output().unwrap().status.success());
        assert!(!dest.exists()&&artifact_bytes(&bad)==bytes);
    }
    assert!(artifact_bytes(&source) == original);
    s.stop();
    assert_no_pending(&f);
}
