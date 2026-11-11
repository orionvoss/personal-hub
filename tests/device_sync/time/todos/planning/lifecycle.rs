use super::*;

#[test]
fn planning_atomic_lifecycle_independent_deadline_completion_and_dual_projection_identity() {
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
    let mut tb = Terminal::new(&f, &s, b);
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
    let artifact = f.directory.path().join("lifecycle");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    s.stop();
}
