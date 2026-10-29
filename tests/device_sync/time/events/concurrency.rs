use super::*;

#[test]
fn calendar_concurrent_retries_versions_and_real_mid_sql_failure_roll_back_every_table() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    let request = create("retry", "one", standard());
    let (l, r) = thread::scope(|scope| {
        let l = scope.spawn(|| post(&f, &s, &a, &request));
        let r = scope.spawn(|| post(&f, &s, &a, &request));
        (l.join().unwrap(), r.join().unwrap())
    });
    assert_eq!(l.status, 200);
    assert_eq!(r.status, 200);
    assert!(l.body == r.body);
    assert_eq!(f.count("SELECT count(*) FROM event_requests"), 1);
    let left = replace("race-a", 1, data(all_day("2026-10-24", "2026-10-25")));
    let right = replace("race-b", 1, standard());
    let (l, r) = thread::scope(|scope| {
        let l = scope.spawn(|| edit(&f, &s, &a, "one", &left));
        let r = scope.spawn(|| edit(&f, &s, &b, "one", &right));
        (l.join().unwrap(), r.join().unwrap())
    });
    assert!((l.status == 200 && r.status == 409) || (l.status == 409 && r.status == 200));
    assert_eq!(f.count("SELECT version FROM events WHERE id='one'"), 2);
    let snapshot = f.snapshot();
    assert!(edit(&f, &s, &a, "one", &left).body == l.body);
    assert!(edit(&f, &s, &b, "one", &right).body == r.body);
    assert!(f.snapshot() == snapshot);
    for id in ["edit", "delete"] {
        assert_eq!(post(&f, &s, &a, &create(id, id, standard())).status, 200);
    }
    f.connection().execute_batch("CREATE TRIGGER fail_event_receipt BEFORE INSERT ON event_requests WHEN NEW.request_id LIKE 'fail-%' BEGIN SELECT RAISE(ABORT,'acceptance rollback'); END;").unwrap();
    let before = f.snapshot();
    let requests = [
        ("POST", "/events", create("fail-create", "new", standard())),
        (
            "PUT",
            "/events/edit",
            replace("fail-edit", 1, data(all_day("2026-10-24", "2026-10-27"))),
        ),
        ("DELETE", "/events/delete", remove("fail-delete", 1)),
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
        let before = f.snapshot();
        assert!(call(&f, &s, &a, method, path, Some(body)).body == response.body);
        assert!(f.snapshot() == before);
    }
    s.stop();
    println!(
        "PASS calendar atomicity: concurrent retry/version races; real SQL failure after state/log writes; all tables and sequence rolled back; original keys safely retried"
    );
}
