use super::*;

#[test]
fn calendar_two_terminals_crud_moves_conversions_conflicts_and_three_type_isolation() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    assert_eq!(f.count("SELECT count(*) FROM events"), 0);
    let mut ca = Terminal::new(&f, &s, a.clone());
    let mut cb = Terminal::new(&f, &s, b.clone());
    let original = create("shared", "shared", standard());
    let made = post(&f, &s, &a, &original);
    assert_eq!(made.status, 200);
    assert_eq!(made.body["event"]["version"], 1);
    assert!(made.body["event"]["data"]["time"]["start_at"] == "2026-10-24T15:30:00.000000000Z");
    let mut equivalent = original.clone();
    equivalent["data"]["time"]["start_at"] = json!("2026-10-24T15:30:00Z");
    equivalent["data"]["time"]["end_at"] = json!("2026-10-24T17:30:00Z");
    assert!(post(&f, &s, &a, &equivalent).body == made.body);
    cb.sync(&f, &s);
    assert!(cb.item("event", "shared") == &made.body["event"]);
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/todos",
            Some(&json!({"request_id":"shared","id":"shared","base_version":0,"title":"模拟待办"}))
        )
        .status,
        200
    );
    assert_eq!(
        push(&f, &s, &a, &put("shared", "shared", 0, "legacy fixture")).status,
        200
    );
    let moved = data(timed(
        "2026-10-26T10:00:00Z",
        "2026-10-26T11:00:00Z",
        "Europe/London",
    ));
    assert_eq!(
        edit(&f, &s, &b, "shared", &replace("move", 1, moved)).status,
        200
    );
    ca.sync(&f, &s);
    assert_eq!(ca.item("event", "shared")["version"], 2);
    assert_eq!(
        query(&f, &s, &a, "2026-10-24", "2026-10-26", "Asia/Hong_Kong").body["events"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    let all = data(all_day("2026-12-31", "2027-01-03"));
    let transition = replace("to-all-day", 2, all.clone());
    let changed = edit(&f, &s, &a, "shared", &transition);
    assert_eq!(changed.status, 200);
    assert!(
        changed.body["event"]["data"]["time"]
            .get("start_at")
            .is_none()
    );
    let same = edit(
        &f,
        &s,
        &a,
        "shared",
        &replace("same-state-new-key", 3, all.clone()),
    );
    assert_eq!(same.status, 200);
    assert_eq!(same.body["event"]["version"], 4);
    let conflict_body = replace("stale", 2, all);
    let conflict = edit(&f, &s, &b, "shared", &conflict_body);
    assert_eq!(conflict.status, 409);
    assert_eq!(conflict.body["error"], "version_conflict");
    let before = f.snapshot();
    assert!(post(&f, &s, &a, &original).body == made.body);
    assert!(edit(&f, &s, &a, "shared", &transition).body == changed.body);
    assert!(f.snapshot() == before);
    assert_eq!(
        edit(&f, &s, &a, "shared", &replace("shared", 4, standard())).body["error"],
        "idempotency_key_reused"
    );
    assert_eq!(
        post(&f, &s, &b, &create("shared", "other", standard())).status,
        200
    );
    let gone = drop_event(&f, &s, &b, "shared", &remove("delete", 4));
    assert_eq!(gone.status, 200);
    assert_eq!(gone.body["event"]["deleted"], true);
    assert!(gone.body["event"]["data"].is_null());
    ca.sync(&f, &s);
    cb.sync(&f, &s);
    assert!(ca.state == cb.state);
    assert_eq!(ca.item("event", "shared")["version"], 5);
    assert_eq!(ca.item("todo", "shared")["version"], 1);
    assert_eq!(ca.item("record", "shared")["version"], 1);
    assert_eq!(call(&f, &s, &a, "GET", "/events/shared", None).status, 404);
    for (method, path, body) in [
        ("POST", "/events", create("recreate", "shared", standard())),
        ("PUT", "/events/shared", replace("old", 1, standard())),
        ("PUT", "/events/shared", replace("latest", 5, standard())),
        ("DELETE", "/events/shared", remove("again", 5)),
    ] {
        assert_eq!(
            call(&f, &s, &a, method, path, Some(&body)).body["error"],
            "event_deleted"
        );
    }
    assert!(edit(&f, &s, &b, "shared", &conflict_body).body == conflict.body);
    assert_eq!(
        push(
            &f,
            &s,
            &a,
            &put("legacy-modify", "shared", 1, "test carrier")
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/todos/shared/title",
            Some(&json!({"request_id":"todo-modify","base_version":1,"title":"独立待办"}))
        )
        .status,
        200
    );
    assert_eq!(f.count("SELECT version FROM events WHERE id='shared'"), 5);
    assert_eq!(call(&f, &s, &a, "GET", "/events/other", None).status, 200);
    let backup = f.directory.path().join("mixed");
    backup_ok(&f, "create", &f.db, Some(&backup));
    backup_ok(&f, "check", &backup, None);
    s.stop();
    f.assert_no_credentials_in_logs(&s.log, &[&a, &b]);
    let log = fs::read_to_string(&s.log).unwrap();
    assert!(!log.contains("模拟日历") && !log.contains("测试地点"));
}
