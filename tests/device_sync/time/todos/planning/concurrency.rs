use super::*;

#[test]
fn planning_concurrent_old_writes_and_real_sql_failures_commit_every_table_or_nothing() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    for (i, (method, suffix, fields)) in [
        ("PUT", "/title", json!({"title":"other"})),
        ("PUT", "/completion", json!({"completed":true})),
        ("PUT", "/deadline", json!({"deadline":null})),
        (
            "PUT",
            "",
            json!({"title":"old","completed":true,"deadline":null}),
        ),
        ("DELETE", "", json!({})),
    ]
    .into_iter()
    .enumerate()
    {
        let id = format!("race-{i}");
        assert_eq!(
            call(
                &f,
                &s,
                &a,
                "POST",
                "/todos",
                Some(&create(&id, &id, date("2026-10-26")))
            )
            .status,
            200
        );
        let mut other = fields;
        other["request_id"] = json!(format!("other-{i}"));
        other["base_version"] = json!(1);
        let p = change(&format!("plan-{i}"), 1, date("2026-10-27"));
        let results = thread::scope(|scope| {
            let x = scope.spawn(|| set(&f, &s, &a, &id, &p));
            let y = scope.spawn(|| {
                call(
                    &f,
                    &s,
                    &b,
                    method,
                    &format!("/todos/{id}{suffix}"),
                    Some(&other),
                )
            });
            (x.join().unwrap(), y.join().unwrap())
        });
        assert!(matches!(
            (results.0.status, results.1.status),
            (200, 409) | (409, 200)
        ));
        assert_eq!(
            f.count(&format!("SELECT version FROM todos WHERE id='{id}'")),
            2
        );
    }
    let body = create("same-key", "retry", date("2026-10-26"));
    let (x, y) = thread::scope(|scope| {
        let x = scope.spawn(|| call(&f, &s, &a, "POST", "/todos", Some(&body)));
        let y = scope.spawn(|| call(&f, &s, &a, "POST", "/todos", Some(&body)));
        (x.join().unwrap(), y.join().unwrap())
    });
    assert_eq!(x.status, 200);
    assert!(x.body == y.body);
    for (method, path, body) in [
        (
            "POST",
            "/todos",
            create("fail-create", "new", date("2026-10-26")),
        ),
        (
            "PUT",
            "/todos/retry/plan",
            change("fail-set", 1, date("2026-10-27")),
        ),
        (
            "PUT",
            "/todos/retry/details",
            json!({"request_id":"fail-full","base_version":2,"title":"all","completed":true,"deadline":null,"plan":date("2026-10-28")}),
        ),
        (
            "PUT",
            "/todos/retry/plan",
            change("fail-clear", 3, Value::Null),
        ),
        (
            "DELETE",
            "/todos/retry",
            json!({"request_id":"fail-delete","base_version":4}),
        ),
    ] {
        f.connection().execute_batch("CREATE TRIGGER fail_plan_receipt BEFORE INSERT ON todo_requests BEGIN SELECT RAISE(ABORT,'fixture'); END").unwrap();
        let before = f.snapshot();
        assert_eq!(call(&f, &s, &a, method, path, Some(&body)).status, 500);
        assert!(f.snapshot() == before);
        f.connection()
            .execute_batch("DROP TRIGGER fail_plan_receipt")
            .unwrap();
        let result = call(&f, &s, &a, method, path, Some(&body));
        assert_eq!(result.status, 200);
        assert!(call(&f, &s, &a, method, path, Some(&body)).body == result.body);
    }
    let frozen = change("frozen-conflict", 1, Value::Null);
    let conflict = set(&f, &s, &b, "retry", &frozen);
    assert_eq!(conflict.status, 409);
    let before = f.snapshot();
    let generation = f.generation();
    let pid = s.pid;
    s.stop();
    let mut next = Server::start(&f);
    assert_ne!(next.pid, pid);
    assert_eq!(f.generation(), generation);
    assert!(f.snapshot() == before);
    assert!(set(&f, &next, &b, "retry", &frozen).body == conflict.body);
    assert!(call(&f, &next, &a, "POST", "/todos", Some(&body)).body == x.body);
    let artifact = f.directory.path().join("concurrency");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    next.stop();
}
