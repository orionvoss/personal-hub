use super::*;

#[test]
fn calendar_restore_lifecycle_sql_failure_concurrency_and_restart() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    assert_eq!(series(&f, &s, &a, "one", 4).status, 200);
    let cancel = op("cancel", 1);
    let cancel_result = call(
        &f,
        &s,
        &a,
        "DELETE",
        "/event-series/one/instances/0",
        Some(&cancel),
    );
    assert_eq!(cancel_result.status, 200);
    for (pos, version, date) in [(1, 2, "2026-10-26"), (2, 3, "2027-01-01")] {
        assert_eq!(call(&f, &s, &a, "PUT", &format!("/event-series/one/instances/{pos}"), Some(&json!({"request_id":format!("edit-{pos}"),"base_version":version,"data":data("changed",date)}))).status, 200);
    }
    for (version, pos) in (4..).zip([0, 1, 2]) {
        let request = op(&format!("restore-{pos}"), version);
        let restored = restore(&f, &s, &a, "one", pos, &request);
        assert_eq!(restored.status, 200);
        let before = f.snapshot();
        assert!(restore(&f, &s, &a, "one", pos, &request).body == restored.body);
        assert!(before == f.snapshot());
        let instance = call(
            &f,
            &s,
            &b,
            "GET",
            &format!("/event-series/one/instances/{pos}"),
            None,
        );
        assert_eq!(instance.body["instance"]["id"], format!("s:one:{pos}"));
        assert_eq!(instance.body["instance"]["exception"], false);
        assert_eq!(
            restored.body["series"]["data"]["exceptions"]
                .as_array()
                .unwrap()
                .len(),
            2 - pos as usize
        );
        let duplicate = restore(
            &f,
            &s,
            &a,
            "one",
            pos,
            &op(&format!("duplicate-{pos}"), version + 1),
        );
        assert_eq!(duplicate.body["error"], "exception_not_found");
        assert!(
            restore(
                &f,
                &s,
                &a,
                "one",
                pos,
                &op(&format!("duplicate-{pos}"), version + 1)
            )
            .body
                == duplicate.body
        );
        if pos == 0 {
            let locked = call(
                &f,
                &s,
                &a,
                "PUT",
                "/event-series/one",
                Some(
                    &json!({"request_id":"locked","base_version":5,"data":data("defaults","2026-11-01"),"rule":rule(4)}),
                ),
            );
            assert_eq!(locked.body["error"], "series_schedule_locked");
        }
    }
    assert!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/event-series/one/instances/0",
            Some(&cancel)
        )
        .body
            == cancel_result.body
    );
    assert_eq!(
        restore(&f, &s, &a, "one", 0, &cancel).body["error"],
        "idempotency_key_reused"
    );
    let mut ta = Terminal::new(&f, &s, a.clone());
    let mut tb = Terminal::new(&f, &s, b.clone());
    ta.sync(&f, &s);
    tb.sync(&f, &s);
    assert!(ta.item("series", "one") == tb.item("series", "one"));
    assert!(
        ta.item("series", "one")["data"]["exceptions"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(call(&f, &s, &a, "PUT", "/event-series/one", Some(&json!({"request_id":"unlocked","base_version":7,"data":data("defaults","2026-11-01"),"rule":rule(4)}))).status, 200);
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/event-series/one",
            Some(&op("gone", 8))
        )
        .status,
        200
    );
    assert_eq!(
        restore(&f, &s, &b, "one", 0, &op("cannot-revive", 9)).body["error"],
        "series_deleted"
    );
    assert!(restore(&f, &s, &a, "one", 0, &op("restore-0", 4)).body["series"]["data"].is_object());

    assert_eq!(series(&f, &s, &a, "sql-one", 3).status, 200);
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/event-series/sql-one/instances/1",
            Some(&op("sql-cancel", 1))
        )
        .status,
        200
    );
    let sql_request = op("sql-restore", 2);
    f.connection().execute_batch("CREATE TRIGGER fail_restore BEFORE INSERT ON series_requests WHEN NEW.request_id LIKE 'sql-%' BEGIN SELECT RAISE(ABORT,'fixture'); END").unwrap();
    let before = f.snapshot();
    assert_eq!(restore(&f, &s, &a, "sql-one", 1, &sql_request).status, 500);
    assert!(before == f.snapshot());
    f.connection()
        .execute_batch("DROP TRIGGER fail_restore")
        .unwrap();
    let sc = f.count("SELECT count(*) FROM sync_changes");
    let results = thread::scope(|scope| {
        let jobs: Vec<_> = (0..4)
            .map(|_| scope.spawn(|| restore(&f, &s, &a, "sql-one", 1, &sql_request)))
            .collect();
        jobs.into_iter()
            .map(|j| j.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert!(
        results
            .iter()
            .all(|r| r.status == 200 && r.body == results[0].body)
    );
    assert_eq!(f.count("SELECT count(*) FROM sync_changes"), sc + 1);
    let sql_stale = op("sql-stale", 2);
    let sql_conflict = restore(&f, &s, &b, "sql-one", 1, &sql_stale);
    assert_eq!(sql_conflict.body["error"], "version_conflict");

    let mut race_receipts = Vec::new();
    for (id, delete) in [("race-edit", false), ("race-del", true)] {
        let base_sc = f.count("SELECT count(*) FROM sync_changes");
        series(&f, &s, &a, id, 2);
        call(
            &f,
            &s,
            &a,
            "DELETE",
            &format!("/event-series/{id}/instances/0"),
            Some(&op(&format!("{id}-cancel"), 1)),
        );
        let restore_req = op(&format!("{id}-restore"), 2);
        let whole = if delete {
            op(&format!("{id}-whole"), 2)
        } else {
            json!({"request_id":format!("{id}-whole"),"base_version":2,"data":data("new defaults","2026-10-25"),"rule":rule(2)})
        };
        let (one, two) = thread::scope(|scope| {
            let x = scope.spawn(|| restore(&f, &s, &a, id, 0, &restore_req));
            let y = scope.spawn(|| {
                call(
                    &f,
                    &s,
                    &b,
                    if delete { "DELETE" } else { "PUT" },
                    &format!("/event-series/{id}"),
                    Some(&whole),
                )
            });
            (x.join().unwrap(), y.join().unwrap())
        });
        assert!([one.status, two.status] == [200, 409] || [one.status, two.status] == [409, 200]);
        assert_eq!(
            f.count(&format!(
                "SELECT version FROM calendar_series WHERE id='{id}'"
            )),
            3
        );
        assert_eq!(f.count("SELECT count(*) FROM sync_changes"), base_sc + 3);
        assert!(restore(&f, &s, &a, id, 0, &restore_req).body == one.body);
        assert!(
            call(
                &f,
                &s,
                &b,
                if delete { "DELETE" } else { "PUT" },
                &format!("/event-series/{id}"),
                Some(&whole)
            )
            .body
                == two.body
        );
        race_receipts.push((id, restore_req, one.body));
    }

    let generation = f.generation();
    let snapshot = f.snapshot();
    let pid = s.pid;
    s.stop();
    let mut next = Server::start(&f);
    assert_ne!(pid, next.pid);
    assert_eq!(f.generation(), generation);
    assert!(restore(&f, &next, &a, "sql-one", 1, &sql_request).body == results[0].body);
    assert!(restore(&f, &next, &b, "sql-one", 1, &sql_stale).body == sql_conflict.body);
    for (id, req, body) in &race_receipts {
        assert!(restore(&f, &next, &a, id, 0, req).body == *body);
    }
    assert!(snapshot == f.snapshot());
    next.stop();
}
