use super::*;

#[test]
fn recurrence_concurrent_retries_versions_and_sql_receipt_failure_roll_back_the_aggregate() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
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
    assert_eq!(f.count("SELECT count(*) FROM sync_changes"), 1);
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
}
