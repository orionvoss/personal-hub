use super::*;

#[test]
fn recurrence_lifecycle_edits_concurrency_and_sql_rollback() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    let original = create("shared", "shared", standard(), daily());
    let created = post(&f, &s, &a, &original);
    assert_eq!(created.status, 200);
    let initial = query(&f, &s, &a, "2026-10-25", "2026-10-30", "UTC");
    assert_eq!(positions(&initial), [0, 1, 2, 3, 4]);
    let mut expected = initial.body.clone();
    expected["time_zone"] = json!("Pacific/Auckland");
    assert!(query(&f, &s, &a, "2026-10-25", "2026-10-30", "Pacific/Auckland").body == expected);
    let stable = initial.body["events"][1]["id"].clone();
    let moved = instance("move", 1, data("2027-01-01", "2027-01-04"));
    assert_eq!(
        call(
            &f,
            &s,
            &b,
            "PUT",
            "/event-series/shared/instances/1",
            Some(&moved)
        )
        .status,
        200
    );
    assert_eq!(
        positions(&query(&f, &s, &a, "2026-10-25", "2026-10-30", "UTC")),
        [0, 2, 3, 4]
    );
    let entered = query(&f, &s, &a, "2027-01-02", "2027-01-03", "UTC");
    assert_eq!(positions(&entered), [1]);
    assert!(entered.body["events"][0]["id"] == stable);
    assert_eq!(entered.body["events"][0]["nominal_date"], "2026-10-26");
    assert_eq!(
        query(&f, &s, &a, "2027-01-04", "2027-01-05", "UTC").body["events"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/event-series/shared/instances/2",
            Some(&remove("cancel", 2))
        )
        .status,
        200
    );
    assert_eq!(
        positions(&query(&f, &s, &a, "2026-10-25", "2026-11-01", "UTC")),
        [0, 3, 4]
    );
    assert_eq!(
        call(&f, &s, &a, "GET", "/event-series/shared/instances/2", None).status,
        404
    );
    let mut locked = replace(
        "locked",
        3,
        standard(),
        rule("weekly", 1, json!({"type":"never"})),
    );
    locked["rule"]["weekdays"] = json!([7]);
    let rejected = call(&f, &s, &a, "PUT", "/event-series/shared", Some(&locked));
    assert_eq!(rejected.status, 409);
    assert_eq!(rejected.body["error"], "series_schedule_locked");
    let mut metadata = standard();
    metadata["title"] = json!("series title changed");
    let updated = call(
        &f,
        &s,
        &a,
        "PUT",
        "/event-series/shared",
        Some(&replace("metadata", 3, metadata, daily())),
    );
    assert_eq!(updated.status, 200);
    assert_eq!(
        updated.body["series"]["data"]["exceptions"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(call(&f, &s, &a, "PUT", "/event-series/shared", Some(&locked)).body == rejected.body);
    let out = instance("move-out", 4, data("2028-02-01", "2028-02-02"));
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/event-series/shared/instances/1",
            Some(&out)
        )
        .status,
        200
    );
    assert_eq!(
        query(&f, &s, &a, "2027-01-01", "2027-01-05", "UTC").body["events"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        positions(&query(&f, &s, &a, "2028-02-01", "2028-02-02", "UTC")),
        [1]
    );
    let mut ca = Terminal::new(&f, &s, a.clone());
    let mut cb = Terminal::new(&f, &s, b.clone());
    ca.sync(&f, &s);
    cb.sync(&f, &s);
    assert!(ca.state == cb.state);
    assert_eq!(
        ca.item("series", "shared")["data"]["exceptions"][0]["position"],
        1
    );
    let before = f.snapshot();
    assert!(post(&f, &s, &a, &original).body == created.body);
    assert!(f.snapshot() == before);
    let gone = call(
        &f,
        &s,
        &b,
        "DELETE",
        "/event-series/shared",
        Some(&remove("delete", 5)),
    );
    assert_eq!(gone.status, 200);
    assert_eq!(gone.body["series"]["deleted"], true);
    ca.sync(&f, &s);
    cb.sync(&f, &s);
    assert!(ca.state == cb.state);
    assert_eq!(ca.item("series", "shared")["deleted"], true);
    for (start, end) in [
        ("2026-10-25", "2026-10-30"),
        ("2028-02-01", "2028-02-03"),
        ("9998-01-01", "9998-01-02"),
    ] {
        assert!(
            query(&f, &s, &a, start, end, "UTC").body["events"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }
    assert_eq!(
        post(&f, &s, &a, &create("revive", "shared", standard(), daily())).body["error"],
        "series_deleted"
    );
    // Same raw ID and request key in every authority namespace must remain distinct.
    assert_eq!(
        push(&f, &s, &a, &put("shared", "shared", 0, "legacy fixture")).status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/todos",
            Some(&json!({"request_id":"shared","id":"shared","base_version":0,"title":"todo fixture"}))
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/events",
            Some(&json!({"request_id":"shared","id":"shared","base_version":0,"data":standard()}))
        )
        .status,
        200
    );
    ca.sync(&f, &s);
    cb.sync(&f, &s);
    assert!(ca.state == cb.state);
    assert_eq!(ca.item("series", "shared")["deleted"], true);
    for kind in ["record", "todo", "event"] {
        assert_eq!(ca.item(kind, "shared")["deleted"], false);
    }
    let backup = f.directory.path().join("all");
    backup_ok(&f, "create", &f.db, Some(&backup));
    backup_ok(&f, "check", &backup, None);

    assert_eq!(
        post(&f, &s, &a, &create("edit", "edit", standard(), daily())).status,
        200
    );
    let before = call(&f, &s, &a, "GET", "/event-series/edit/instances/1", None);
    let r = rule("monthly", 2, json!({"type":"until","date":"2027-12-25"}));
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/event-series/edit",
            Some(&replace(
                "rule-edit",
                1,
                data("2026-12-25", "2026-12-26"),
                r
            ))
        )
        .status,
        200
    );
    let after = call(&f, &s, &a, "GET", "/event-series/edit/instances/1", None);
    assert!(after.body["instance"]["id"] == before.body["instance"]["id"]);
    assert_eq!(after.body["instance"]["nominal_date"], "2027-02-25");
    let moved = json!({"title":"precise moved","time":{"type":"timed","start_at":"2026-12-31T23:59:59.999999999Z","end_at":"2027-01-02T00:00:00.000000000Z","time_zone":"UTC"}});
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/event-series/edit/instances/1",
            Some(&instance("move-exact", 2, moved))
        )
        .status,
        200
    );
    let inside = query(&f, &s, &a, "2027-01-01", "2027-01-02", "UTC");
    assert_eq!(positions(&inside), [1]);
    assert!(inside.body["events"][0]["id"] == before.body["instance"]["id"]);
    assert!(
        query(&f, &s, &a, "2027-01-02", "2027-01-03", "UTC").body["events"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        query(&f, &s, &a, "2027-02-25", "2027-02-26", "UTC").body["events"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let original_win = query(&f, &s, &a, "2026-12-31", "2027-01-01", "UTC");
    assert_eq!(positions(&original_win), [1]);
    assert!(query(&f, &s, &a, "2026-12-31", "2027-01-01", "UTC").body == original_win.body);

    let sc = f.count("SELECT count(*) FROM sync_changes");
    let body = create("one", "one", standard(), daily());
    let statuses = thread::scope(|scope| {
        let handles: Vec<_> = (0..4)
            .map(|_| scope.spawn(|| post(&f, &s, &a, &body).status))
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(statuses, [200; 4]);
    assert_eq!(f.count("SELECT count(*) FROM sync_changes"), sc + 1);
    let first = instance("race-a", 1, data("2027-01-01", "2027-01-02"));
    let second = remove("race-b", 1);
    let (r1, r2) = thread::scope(|scope| {
        let a = scope.spawn(|| {
            call(
                &f,
                &s,
                &a,
                "PUT",
                "/event-series/one/instances/1",
                Some(&first),
            )
        });
        let b = scope.spawn(|| call(&f, &s, &b, "DELETE", "/event-series/one", Some(&second)));
        (a.join().unwrap(), b.join().unwrap())
    });
    assert!([r1.status, r2.status] == [200, 409] || [r1.status, r2.status] == [409, 200]);
    assert!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/event-series/one/instances/1",
            Some(&first)
        )
        .body
            == r1.body
    );
    assert!(call(&f, &s, &b, "DELETE", "/event-series/one", Some(&second)).body == r2.body);
    assert_eq!(
        post(&f, &s, &a, &create("two", "two", standard(), daily())).status,
        200
    );
    f.connection().execute_batch("CREATE TRIGGER fail_series BEFORE INSERT ON series_requests BEGIN SELECT RAISE(ABORT,'isolated fixture'); END;").unwrap();
    for (method, path, body) in [
        (
            "POST",
            "/event-series",
            create("fail-create", "three", standard(), daily()),
        ),
        (
            "PUT",
            "/event-series/two/instances/0",
            instance("fail-move", 1, data("2027-01-01", "2027-01-03")),
        ),
        (
            "DELETE",
            "/event-series/two/instances/1",
            remove("fail-cancel", 1),
        ),
        (
            "PUT",
            "/event-series/two",
            replace("fail-group", 1, standard(), daily()),
        ),
        ("DELETE", "/event-series/two", remove("fail-delete", 1)),
    ] {
        let before = f.snapshot();
        assert_eq!(call(&f, &s, &a, method, path, Some(&body)).status, 500);
        assert!(f.snapshot() == before);
    }
    f.connection()
        .execute_batch("DROP TRIGGER fail_series")
        .unwrap();
    let retry = instance("fail-move", 1, data("2027-01-01", "2027-01-03"));
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/event-series/two/instances/0",
            Some(&retry)
        )
        .status,
        200
    );
    let before = f.snapshot();
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/event-series/two/instances/0",
            Some(&retry)
        )
        .status,
        200
    );
    assert!(f.snapshot() == before);
    let generation = f.generation();
    let old_pid = s.pid;
    s.stop();
    let mut next = Server::start(&f);
    assert_ne!(old_pid, next.pid);
    assert_eq!(generation, f.generation());
    assert!(f.snapshot() == before);
    assert_eq!(
        call(
            &f,
            &next,
            &a,
            "PUT",
            "/event-series/one/instances/1",
            Some(&first)
        )
        .status,
        r1.status
    );
    assert_eq!(
        call(&f, &next, &b, "DELETE", "/event-series/one", Some(&second)).status,
        r2.status
    );
    assert_eq!(
        positions(&query(&f, &next, &a, "2027-01-01", "2027-01-03", "UTC"))
            .iter()
            .filter(|p| **p == 0)
            .count(),
        1
    );
    next.stop();
    f.assert_no_credentials_in_logs(&next.log, &[&a, &b]);
}
