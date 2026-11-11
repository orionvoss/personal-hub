use super::*;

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
    let restored = restore_fixture(&artifact, "restored");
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
