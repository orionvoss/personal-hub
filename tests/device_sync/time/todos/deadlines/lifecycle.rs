use super::*;

#[test]
fn deadlines_atomic_creation_conversion_moves_completion_and_one_authority_sync() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    let first = call(
        &f,
        &s,
        &a,
        "POST",
        "/todos",
        Some(&create("create", "one", date("2026-10-26"))),
    );
    assert_eq!(first.status, 200);
    assert_eq!(first.body["sequence"], 1);
    let mut tb = Terminal::new(&f, &s, b);
    tb.sync(&f, &s);
    assert!(tb.item("todo", "one") == &first.body["todo"]);
    let r = query(&f, &s, &a, "2026-10-26", "2026-10-27", "UTC");
    assert_eq!(todo_ids(&r), ["one"]);
    assert!(r.body["todos"][0] == first.body["todo"]);
    assert_eq!(f.count("SELECT count(*) FROM events"), 0);
    assert_eq!(f.count("SELECT count(*) FROM calendar_series"), 0);
    let moved = set(&f, &s, &a, "one", &change("move", 1, date("2026-10-27")));
    assert_eq!(moved.status, 200);
    assert!(todo_ids(&query(&f, &s, &a, "2026-10-26", "2026-10-27", "UTC")).is_empty());
    assert_eq!(
        todo_ids(&query(
            &f,
            &s,
            &a,
            "2026-10-27",
            "2026-10-28",
            "America/New_York"
        )),
        ["one"]
    );
    let exact = point("2026-10-27T00:00:00.123456789+08:00");
    let r = set(&f, &s, &a, "one", &change("instant", 2, exact));
    assert_eq!(r.status, 200);
    assert_eq!(
        r.body["todo"]["deadline"]["at"],
        "2026-10-26T16:00:00.123456789Z"
    );
    assert_eq!(
        todo_ids(&query(&f, &s, &a, "2026-10-26", "2026-10-27", "UTC")),
        ["one"]
    );
    assert!(todo_ids(&query(&f, &s, &a, "2026-10-27", "2026-10-28", "UTC")).is_empty());
    let details = json!({"request_id":"details","base_version":3,"title":"updated","completed":true,"deadline":r.body["todo"]["deadline"]});
    let r = call(&f, &s, &a, "PUT", "/todos/one", Some(&details));
    assert_eq!(r.status, 200);
    assert_eq!(r.body["todo"]["completed"], true);
    let r = call(
        &f,
        &s,
        &a,
        "PUT",
        "/todos/one/completion",
        Some(&json!({"request_id":"undo","base_version":4,"completed":false})),
    );
    assert_eq!(r.status, 200);
    assert!(r.body["todo"]["deadline"].is_object());
    let r = call(
        &f,
        &s,
        &a,
        "PUT",
        "/todos/one/title",
        Some(&json!({"request_id":"title","base_version":5,"title":"renamed"})),
    );
    assert_eq!(r.status, 200);
    assert!(r.body["todo"]["deadline"].is_object());
    assert_eq!(
        set(
            &f,
            &s,
            &a,
            "one",
            &change("date-again", 6, date("2026-10-28"))
        )
        .status,
        200
    );
    let clear = change("clear", 7, Value::Null);
    let r = set(&f, &s, &a, "one", &clear);
    assert_eq!(r.status, 200);
    assert!(r.body["todo"].get("deadline").is_none());
    assert!(todo_ids(&query(&f, &s, &a, "2026-10-01", "2026-11-01", "UTC")).is_empty());
    assert_eq!(
        todo_ids(&call(
            &f,
            &s,
            &a,
            "GET",
            "/todos?due=none&time_zone=UTC",
            None
        )),
        ["one"]
    );
    let deleted = call(
        &f,
        &s,
        &a,
        "DELETE",
        "/todos/one",
        Some(&json!({"request_id":"delete","base_version":8})),
    );
    assert_eq!(deleted.status, 200);
    assert!(todo_ids(&call(&f, &s, &a, "GET", "/todos", None)).is_empty());
    assert_eq!(call(&f, &s, &a, "GET", "/todos/one", None).status, 404);
    assert_eq!(
        set(&f, &s, &a, "one", &change("revive", 9, date("2026-10-30"))).body["error"],
        "todo_deleted"
    );
    assert!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/todos",
            Some(&create("create", "one", date("2026-10-26")))
        )
        .body
            == first.body
    );
    tb.sync(&f, &s);
    assert!(tb.item("todo", "one") == &deleted.body["todo"]);
    assert_eq!(f.count("SELECT count(*) FROM todos"), 1);
    let artifact = f.directory.path().join("all-transitions");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    s.stop();
    assert_no_pending(&f);
}
