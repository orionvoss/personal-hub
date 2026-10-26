use super::*;
fn history(c: &Connection) -> Vec<Vec<String>> {
    [
        "SELECT json_array(id,version,deleted,title,completed,deadline) FROM todos ORDER BY id",
        "SELECT json_array(sequence,record_id,version,deleted,content,device_id,entity_type,todo_id,title,completed,event_id,event_data,series_id,series_data,deadline) FROM sync_changes ORDER BY sequence",
        "SELECT json_array(device_id,request_id,request_json,response_status,response_json) FROM todo_requests ORDER BY device_id,request_id",
        "SELECT json_array(id,version,deleted,data) FROM events ORDER BY id",
        "SELECT json_array(id,version,deleted,data) FROM calendar_series ORDER BY id",
    ].iter().map(|sql| c.prepare(sql).unwrap().query_map([],|r|r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap()).collect()
}
fn seed_seven(f: &Fixture) -> PathBuf {
    let a = seed_v4(f);
    let c = f.connection();
    for sql in [
        include_str!("../../migrations/0005_time_todos.sql"),
        include_str!("../../migrations/0006_calendar_events.sql"),
        include_str!("../../migrations/0007_recurring_events.sql"),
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
#[test]
fn deadlines_schema_seven_readonly_backup_private_restore_and_exact_old_receipts() {
    let f = Fixture::new();
    let a = seed_seven(&f);
    let before = fs::read(&f.db).unwrap();
    let receipts =
        f.rows("SELECT request_json || response_json FROM todo_requests ORDER BY request_id");
    let event_receipts =
        f.rows("SELECT request_json || response_json FROM event_requests ORDER BY request_id");
    let series_receipts =
        f.rows("SELECT request_json || response_json FROM series_requests ORDER BY request_id");
    let artifact = f.directory.path().join("old-seven");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    let bytes = artifact_bytes(&artifact);
    assert!(fs::read(&f.db).unwrap() == before);
    assert_eq!(f.count("PRAGMA user_version"), 7);
    for n in 0..2 {
        let mut r = Fixture::new();
        let dest = r.directory.path().join(format!("restore-{n}"));
        backup_ok(&r, "restore", &artifact, Some(&dest));
        r.db = dest.join("database.sqlite3");
        assert_eq!(r.count("PRAGMA user_version"), 10);
        assert_eq!(
            r.count("SELECT count(*) FROM todos WHERE deadline IS NOT NULL"),
            0
        );
        assert!(
            r.rows("SELECT request_json || response_json FROM todo_requests ORDER BY request_id")
                == receipts
        );
        assert!(
            r.rows("SELECT request_json || response_json FROM event_requests ORDER BY request_id")
                == event_receipts
        );
        assert!(
            r.rows("SELECT request_json || response_json FROM series_requests ORDER BY request_id")
                == series_receipts
        );
        let b = r.add("new");
        let mut rs = Server::start(&r);
        let mut terminal = Terminal::new(&r, &rs, b);
        terminal.sync(&r, &rs);
        assert!(
            terminal
                .item("todo", "legacy-todo")
                .get("deadline")
                .is_none()
        );
        assert_eq!(terminal.item("event", "old-event")["version"], 1);
        assert_eq!(terminal.item("series", "old-series")["version"], 2);
        assert_eq!(
            terminal.item("series", "old-series")["data"]["exceptions"][0]["cancelled"],
            true
        );
        rs.stop();
        assert_no_pending(&r);
    }
    let mut s = Server::start(&f);
    assert_eq!(f.count("PRAGMA user_version"), 10);
    let old_create =
        json!({"request_id":"old-create","id":"legacy-todo","base_version":0,"title":"legacy"});
    let old_conflict = json!({"request_id":"old-conflict","base_version":0,"title":"stale"});
    let first = call(&f, &s, &a, "POST", "/todos", Some(&old_create));
    let conflict = call(
        &f,
        &s,
        &a,
        "PUT",
        "/todos/legacy-todo/title",
        Some(&old_conflict),
    );
    assert_eq!(first.status, 200);
    assert_eq!(conflict.status, 409);
    assert_eq!(
        set(
            &f,
            &s,
            &a,
            "legacy-todo",
            &change("new-deadline", 1, date("2026-10-26"))
        )
        .status,
        200
    );
    let pid = s.pid;
    s.stop();
    let mut next = Server::start(&f);
    assert_ne!(next.pid, pid);
    let replay = call(&f, &next, &a, "POST", "/todos", Some(&old_create));
    assert!(replay.body == first.body && replay.body["todo"].get("deadline").is_none());
    let replay = call(
        &f,
        &next,
        &a,
        "PUT",
        "/todos/legacy-todo/title",
        Some(&old_conflict),
    );
    assert!(replay.body == conflict.body && replay.body["current"].get("deadline").is_none());
    assert!(
        call(&f, &next, &a, "GET", "/todos/legacy-todo", None).body["todo"]["deadline"].is_object()
    );
    let data = json!({"title":"legacy-calendar","description":null,"location":null,"time":{"type":"all_day","start_date":"2026-10-26","end_date":"2026-10-27"}});
    let rule =
        json!({"frequency":"daily","interval":1,"weekdays":[],"ending":{"type":"count","count":3}});
    let replay = call(
        &f,
        &next,
        &a,
        "POST",
        "/events",
        Some(&json!({"request_id":"old-event","id":"old-event","base_version":0,"data":data})),
    );
    assert_eq!(replay.status, 200);
    assert_eq!(replay.body["event"]["version"], 1);
    let replay = call(
        &f,
        &next,
        &a,
        "POST",
        "/event-series",
        Some(
            &json!({"request_id":"old-series","id":"old-series","base_version":0,"data":data,"rule":rule}),
        ),
    );
    assert_eq!(replay.status, 200);
    assert_eq!(replay.body["series"]["version"], 1);
    assert_eq!(
        replay.body["series"]["data"]["exceptions"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    let replay = call(
        &f,
        &next,
        &a,
        "DELETE",
        "/event-series/old-series",
        Some(&json!({"request_id":"old-series-conflict","base_version":0})),
    );
    assert_eq!(replay.status, 409);
    assert_eq!(replay.body["current"]["version"], 1);
    assert_eq!(
        call(&f, &next, &a, "GET", "/event-series/old-series", None).body["series"]["version"],
        2
    );
    assert!(
        f.rows("SELECT request_json || response_json FROM event_requests ORDER BY request_id")
            == event_receipts
    );
    assert!(
        f.rows("SELECT request_json || response_json FROM series_requests ORDER BY request_id")
            == series_receipts
    );
    let upgraded = f.directory.path().join("after-upgrade");
    backup_ok(&f, "create", &f.db, Some(&upgraded));
    assert!(artifact_bytes(&artifact) == bytes);
    next.stop();
}

#[test]
fn deadlines_real_migration_eight_failure_after_first_alter_rolls_back() {
    let f = Fixture::new();
    seed_seven(&f);
    f.connection()
        .execute_batch("ALTER TABLE sync_changes ADD COLUMN deadline TEXT")
        .unwrap();
    let before = fs::read(&f.db).unwrap();
    let output = f.command().output().unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("migration 0008_todo_deadlines (version 8) failed")
    );
    assert_eq!(f.count("PRAGMA user_version"), 7);
    assert!(fs::read(&f.db).unwrap() == before);
    assert_eq!(
        f.count("SELECT count(*) FROM pragma_table_info('todos') WHERE name='deadline'"),
        0
    );
}

#[test]
fn deadlines_strict_backup_rejects_state_history_requests_and_receipt_corruption() {
    let f = Fixture::new();
    let a = f.add("A");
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
        set(
            &f,
            &s,
            &a,
            "live",
            &change("instant", 1, point("2026-10-26T10:00:00.123456789Z"))
        )
        .status,
        200
    );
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
        set(&f, &s, &a, "live", &change("conflict", 1, Value::Null)).status,
        409
    );
    let source = f.directory.path().join("valid");
    backup_ok(&f, "create", &f.db, Some(&source));
    let original = artifact_bytes(&source);
    let cases = [
        "UPDATE todos SET deadline=NULL WHERE id='live'",
        "UPDATE sync_changes SET deadline=NULL WHERE todo_id='live' AND version=1",
        "UPDATE todos SET deadline='{\"type\":\"date\",\"date\":\"2026-02-30\"}' WHERE id='live'; UPDATE sync_changes SET deadline='{\"type\":\"date\",\"date\":\"2026-02-30\"}' WHERE todo_id='live' AND version=2",
        "UPDATE sync_changes SET deadline=json_set(deadline,'$.at','2026-10-26T10:00:00.1234567890Z') WHERE todo_id='live' AND version=2",
        "UPDATE sync_changes SET deadline=json_set(deadline,'$.time_zone','invalid') WHERE todo_id='live' AND version=2",
        "UPDATE sync_changes SET deadline='{\"date\":\"2026-10-26\",\"type\":\"date\"}' WHERE todo_id='live' AND version=1",
        "UPDATE todo_requests SET request_json=json_set(request_json,'$.operation.deadline',NULL) WHERE request_id='instant'",
        "UPDATE todo_requests SET response_json=json_remove(response_json,'$.todo.deadline') WHERE request_id='live'",
        "UPDATE todo_requests SET response_json=json_set(response_json,'$.todo.deadline',NULL) WHERE request_id='cleared'",
        "UPDATE todo_requests SET response_json=json_remove(response_json,'$.current.deadline') WHERE request_id='conflict'",
        "DELETE FROM todo_requests WHERE request_id='instant'",
        "UPDATE sync_changes SET deadline='{\"type\":\"date\",\"date\":\"2026-10-26\"}' WHERE todo_id='gone' AND deleted=1",
        "ALTER TABLE todos DROP COLUMN deadline",
    ];
    for (i, sql) in cases.iter().enumerate() {
        let bad = f.directory.path().join(format!("bad-{i}"));
        fs::create_dir(&bad).unwrap();
        for name in ["database.sqlite3", "manifest.json"] {
            fs::copy(source.join(name), bad.join(name)).unwrap();
        }
        let c = Connection::open(bad.join("database.sqlite3")).unwrap();
        c.execute_batch("PRAGMA foreign_keys=OFF; PRAGMA ignore_check_constraints=ON")
            .unwrap();
        c.execute_batch(sql).unwrap();
        c.close().unwrap();
        rehash_artifact(&bad);
        let bytes = artifact_bytes(&bad);
        assert!(
            !backup_command(&f, "check", &bad, None)
                .output()
                .unwrap()
                .status
                .success(),
            "deadline corruption accepted case {i}"
        );
        let dest = f.directory.path().join(format!("reject-{i}"));
        assert!(
            !backup_command(&f, "restore", &bad, Some(&dest))
                .output()
                .unwrap()
                .status
                .success()
        );
        assert!(!dest.exists() && artifact_bytes(&bad) == bytes);
    }
    assert!(artifact_bytes(&source) == original);
    s.stop();
    assert_no_pending(&f);
}

#[test]
fn deadlines_wal_backup_restore_mixed_baselines_and_normal_new_process_replay() {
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
    let frozen = change(
        "wal-deadline",
        1,
        point("2026-10-27T01:30:00.123456789+08:00"),
    );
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
        "/todos/live/deadline",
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
        assert!(terminal.item("todo", "clear").get("deadline").is_none());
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
    // Original receipts in the source still replay after its current deadline changed.
    assert!(set(&f, &s, &a, "live", &frozen).body == success.body);
    assert!(set(&f, &s, &b, "live", &stale).body == conflict.body);
    assert!(artifact_bytes(&artifact) == bytes);
    let fresh = restored.directory.path().join("fresh");
    backup_ok(&restored, "create", &restored.db, Some(&fresh));
    println!(
        "PASS deadline WAL/restore: {writes} overlapping HTTP writes; full mixed baselines, exact precision, clear/delete, conflict and new PID retained"
    );
    next.stop();
    s.stop();
    assert_no_pending(&restored);
    assert_no_pending(&f);
}
