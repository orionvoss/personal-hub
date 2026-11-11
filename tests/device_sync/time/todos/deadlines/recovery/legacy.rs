use super::*;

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
        let r = restore_fixture(&artifact, &format!("restore-{n}"));
        assert_eq!(r.count("PRAGMA user_version"), 20);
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
    assert_eq!(f.count("PRAGMA user_version"), 20);
    f.reauthorize_mock(&a);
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
