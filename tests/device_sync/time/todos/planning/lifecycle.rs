use super::*;

#[test]
fn planning_lifecycle_concurrency_sql_rollback_and_restart() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    let original = create("create", "one", date("2026-10-26"));
    let first = call(&f, &s, &a, "POST", "/todos", Some(&original));
    assert_eq!(first.status, 200);
    assert_eq!(first.body["sequence"], 1);
    let r = query(&f, &s, &a, "2026-10-26", "2026-10-27", "UTC");
    assert_eq!(projection_ids(&r, "todos"), ["one"]);
    assert_eq!(projection_ids(&r, "todo_plans"), ["one"]);
    let mut projection_authority = r.body["todo_plans"][0].clone();
    assert_eq!(projection_authority["plan_index"], 0);
    assert_eq!(
        projection_authority["execution_plan"],
        first.body["todo"]["plan"]
    );
    projection_authority
        .as_object_mut()
        .unwrap()
        .remove("plan_index");
    projection_authority
        .as_object_mut()
        .unwrap()
        .remove("execution_plan");
    assert_eq!(r.body["todos"][0], projection_authority);
    assert_eq!(r.body["todos"][0], first.body["todo"]);
    assert_eq!(f.count("SELECT count(*) FROM events"), 0);
    assert_eq!(f.count("SELECT count(*) FROM calendar_series"), 0);
    let mut tb = Terminal::new(&f, &s, b.clone());
    tb.sync(&f, &s);
    assert!(tb.item("todo", "one") == &first.body["todo"]);
    let moved = set(&f, &s, &a, "one", &change("move", 1, date("2026-10-27")));
    assert_eq!(moved.status, 200);
    let r = query(&f, &s, &a, "2026-10-26", "2026-10-27", "UTC");
    assert_eq!(projection_ids(&r, "todos"), ["one"]);
    assert!(projection_ids(&r, "todo_plans").is_empty());
    assert_eq!(
        projection_ids(
            &query(&f, &s, &a, "2026-10-27", "2026-10-28", "UTC"),
            "todo_plans"
        ),
        ["one"]
    );
    let old = json!({"request_id":"old-details","base_version":2,"title":"legacy edit","deadline":null,"completed":true});
    let edited = call(&f, &s, &a, "PUT", "/todos/one", Some(&old));
    assert_eq!(edited.status, 200);
    assert!(edited.body["todo"]["plan"] == moved.body["todo"]["plan"]);
    assert!(edited.body["todo"].get("deadline").is_none());
    let mut current = edited.body["todo"].clone();
    for (path, body) in [
        (
            "/todos/one/completion",
            json!({"request_id":"undo","base_version":3,"completed":false}),
        ),
        (
            "/todos/one/title",
            json!({"request_id":"title","base_version":4,"title":"title"}),
        ),
        (
            "/todos/one/deadline",
            json!({"request_id":"due","base_version":5,"deadline":{"type":"date","date":"2026-10-28"}}),
        ),
    ] {
        let next = call(&f, &s, &a, "PUT", path, Some(&body));
        assert_eq!(next.status, 200);
        assert!(next.body["todo"]["plan"] == current["plan"]);
        current = next.body["todo"].clone();
    }
    let clear = set(&f, &s, &a, "one", &change("clear", 6, Value::Null));
    assert_eq!(clear.status, 200);
    assert!(clear.body["todo"].get("plan").is_none());
    assert!(clear.body["todo"]["deadline"] == current["deadline"]);
    assert!(
        projection_ids(
            &query(&f, &s, &a, "2026-10-27", "2026-10-28", "UTC"),
            "todo_plans"
        )
        .is_empty()
    );
    let full = json!({"request_id":"full","base_version":7,"title":"complete","completed":true,"deadline":null,"plan":date("2026-10-29")});
    let next = call(&f, &s, &a, "PUT", "/todos/one/details", Some(&full));
    assert_eq!(next.status, 200);
    assert!(next.body["todo"].get("deadline").is_none());
    assert_eq!(next.body["todo"]["completed"], true);
    let r = query(&f, &s, &a, "2026-10-29", "2026-10-30", "UTC");
    assert!(projection_ids(&r, "todos").is_empty());
    assert_eq!(projection_ids(&r, "todo_plans"), ["one"]);
    let del = call(
        &f,
        &s,
        &a,
        "DELETE",
        "/todos/one",
        Some(&json!({"request_id":"delete","base_version":8})),
    );
    assert_eq!(del.status, 200);
    assert!(del.body["todo"].get("plan").is_none() && del.body["todo"].get("deadline").is_none());
    assert_eq!(
        set(&f, &s, &a, "one", &change("revive", 9, date("2026-10-30"))).body["error"],
        "todo_deleted"
    );
    assert_eq!(call(&f, &s, &a, "GET", "/todos/one", None).status, 404);
    assert!(projection_ids(&call(&f, &s, &a, "GET", "/todos", None), "todos").is_empty());
    let r = query(&f, &s, &a, "2026-10-01", "2026-11-01", "UTC");
    assert!(projection_ids(&r, "todo_plans").is_empty() && projection_ids(&r, "todos").is_empty());
    tb.sync(&f, &s);
    assert!(tb.item("todo", "one") == &del.body["todo"]);
    assert!(call(&f, &s, &a, "POST", "/todos", Some(&original)).body == first.body);
    assert!(call(&f, &s, &a, "PUT", "/todos/one", Some(&old)).body == edited.body);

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
    let artifact = f.directory.path().join("lifecycle");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    next.stop();
}
