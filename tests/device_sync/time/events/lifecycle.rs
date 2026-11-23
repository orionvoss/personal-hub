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
    let revoked = f.add("C");
    assert_eq!(
        post(
            &f,
            &s,
            &revoked,
            &create("revoked-seed", "revoked", standard())
        )
        .status,
        200
    );
    assert!(f.admin(&["device", "revoke", "C"]).status.success());

    let retry_req = create("conc-retry", "conc-retry", standard());
    let (l, r) = thread::scope(|scope| {
        let l = scope.spawn(|| post(&f, &s, &a, &retry_req));
        let r = scope.spawn(|| post(&f, &s, &a, &retry_req));
        (l.join().unwrap(), r.join().unwrap())
    });
    assert_eq!(l.status, 200);
    assert_eq!(r.status, 200);
    assert!(l.body == r.body);
    let left = replace("conc-race-a", 1, data(all_day("2026-10-24", "2026-10-25")));
    let right = replace("conc-race-b", 1, standard());
    let (l, r) = thread::scope(|scope| {
        let l = scope.spawn(|| edit(&f, &s, &a, "conc-retry", &left));
        let r = scope.spawn(|| edit(&f, &s, &b, "conc-retry", &right));
        (l.join().unwrap(), r.join().unwrap())
    });
    assert!((l.status == 200 && r.status == 409) || (l.status == 409 && r.status == 200));
    assert_eq!(
        f.count("SELECT version FROM events WHERE id='conc-retry'"),
        2
    );
    let conc_snap = f.snapshot();
    assert!(edit(&f, &s, &a, "conc-retry", &left).body == l.body);
    assert!(edit(&f, &s, &b, "conc-retry", &right).body == r.body);
    assert!(f.snapshot() == conc_snap);
    for id in ["conc-edit", "conc-delete"] {
        assert_eq!(post(&f, &s, &a, &create(id, id, standard())).status, 200);
    }
    f.connection().execute_batch("CREATE TRIGGER fail_event_receipt BEFORE INSERT ON event_requests WHEN NEW.request_id LIKE 'conc-fail-%' BEGIN SELECT RAISE(ABORT,'acceptance rollback'); END;").unwrap();
    let before = f.snapshot();
    let requests = [
        (
            "POST",
            "/events",
            create("conc-fail-create", "conc-new", standard()),
        ),
        (
            "PUT",
            "/events/conc-edit",
            replace(
                "conc-fail-edit",
                1,
                data(all_day("2026-10-24", "2026-10-27")),
            ),
        ),
        (
            "DELETE",
            "/events/conc-delete",
            remove("conc-fail-delete", 1),
        ),
    ];
    for (method, path, body) in &requests {
        assert_eq!(call(&f, &s, &a, method, path, Some(body)).status, 500);
        assert!(
            f.snapshot() == before,
            "independent disk rows, versions, logs, receipts or sequence changed"
        );
    }
    f.connection()
        .execute_batch("DROP TRIGGER fail_event_receipt")
        .unwrap();
    for (method, path, body) in &requests {
        let response = call(&f, &s, &a, method, path, Some(body));
        assert_eq!(response.status, 200);
        let snap = f.snapshot();
        assert!(call(&f, &s, &a, method, path, Some(body)).body == response.body);
        assert!(f.snapshot() == snap);
    }

    ca.sync(&f, &s);
    let state_before_restart = f.snapshot();
    let gen_before_restart = f.generation();
    let old_pid = s.pid;
    s.stop();
    let mut next = Server::start(&f);
    assert_ne!(old_pid, next.pid);
    assert!(f.snapshot() == state_before_restart && f.generation() == gen_before_restart);
    assert_eq!(
        call(&f, &next, &revoked, "GET", "/events/other", None).status,
        401
    );
    assert!(edit(&f, &next, &b, "shared", &conflict_body).body == conflict.body);
    assert!(drop_event(&f, &next, &b, "shared", &remove("delete", 4)).body == gone.body);
    assert_eq!(
        call(&f, &next, &a, "GET", "/events/shared", None).status,
        404
    );
    assert_eq!(
        call(&f, &next, &a, "GET", "/devices/me", None).body["acknowledged_cursor"],
        ca.cursor
    );
    next.stop();
    f.assert_no_credentials_in_logs(&next.log, &[&a, &b, &revoked]);
    let log = fs::read_to_string(&next.log).unwrap();
    assert!(!log.contains("模拟日历") && !log.contains("测试地点"));
}
