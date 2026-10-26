//! Single-plan acceptance through normal processes, HTTP and independent SQL.
use super::{
    backup_restore::{artifact_bytes, assert_no_pending, backup_command, backup_ok, read_snapshot},
    todos::{Terminal, rehash_artifact, seed_v4},
    *,
};
fn call(
    f: &Fixture,
    s: &Server,
    h: &Path,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Response {
    request(f, &s.address, Some(h), method, path, body)
}
fn interval(start: &str, end: &str, zone: &str) -> Value {
    json!({"start_at":start,"end_at":end,"time_zone":zone})
}
fn date(day: &str) -> Value {
    interval(
        &format!("{day}T09:00:00.123456789Z"),
        &format!("{day}T10:00:00.987654321Z"),
        "UTC",
    )
}
fn point(at: &str) -> Value {
    let start = chrono::DateTime::parse_from_rfc3339(at).unwrap();
    let end = start + chrono::Duration::hours(1);
    interval(
        at,
        &end.to_rfc3339_opts(chrono::SecondsFormat::Nanos, false),
        "Asia/Hong_Kong",
    )
}
fn create(key: &str, id: &str, plan: Value) -> Value {
    json!({"request_id":key,"id":id,"base_version":0,"title":"planning fixture","deadline":{"type":"date","date":"2026-10-26"},"plan":plan})
}
fn change(key: &str, version: i64, plan: Value) -> Value {
    json!({"request_id":key,"base_version":version,"plan":plan})
}
fn set(f: &Fixture, s: &Server, h: &Path, id: &str, body: &Value) -> Response {
    call(f, s, h, "PUT", &format!("/todos/{id}/plan"), Some(body))
}
fn query(f: &Fixture, s: &Server, h: &Path, start: &str, end: &str, zone: &str) -> Response {
    call(
        f,
        s,
        h,
        "GET",
        &format!("/events?start_date={start}&end_date={end}&time_zone={zone}"),
        None,
    )
}
fn projection_ids(r: &Response, key: &str) -> Vec<String> {
    r.body[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap().to_owned())
        .collect()
}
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
    assert!(
        r.body["todos"][0] == r.body["todo_plans"][0] && r.body["todos"][0] == first.body["todo"]
    );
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
#[test]
fn planning_real_overlap_nanosecond_dst_midnight_and_binary_sort_with_mixed_roles() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    for (id, start, end) in [
        (
            "left",
            "2024-02-28T23:00:00.000000000Z",
            "2024-02-29T00:00:00.000000000Z",
        ),
        (
            "into",
            "2024-02-28T23:00:00.000000000Z",
            "2024-02-29T00:00:00.000000001Z",
        ),
        (
            "z",
            "2024-02-29T09:00:00.000000000Z",
            "2024-03-01T00:00:00.000000000Z",
        ),
        (
            "A",
            "2024-02-29T09:00:00.000000000Z",
            "2024-03-01T00:00:00.000000000Z",
        ),
        (
            "right",
            "2024-03-01T00:00:00.000000000Z",
            "2024-03-01T01:00:00.000000000Z",
        ),
        (
            "nano",
            "2024-02-29T09:00:00.000000001Z",
            "2024-03-01T00:00:00.000000001Z",
        ),
    ] {
        assert_eq!(
            call(
                &f,
                &s,
                &a,
                "POST",
                "/todos",
                Some(&create(id, id, interval(start, end, "UTC")))
            )
            .status,
            200
        );
    }
    let r = query(&f, &s, &a, "2024-02-29", "2024-03-01", "UTC");
    assert_eq!(r.status, 200);
    assert_eq!(projection_ids(&r, "todo_plans"), ["into", "A", "z", "nano"]);
    assert!(projection_ids(&r, "todos").is_empty());
    assert_eq!(
        projection_ids(
            &query(&f, &s, &a, "2024-03-01", "2024-03-02", "UTC"),
            "todo_plans"
        ),
        ["nano", "right"]
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/todos",
            Some(&create(
                "fold",
                "fold",
                interval(
                    "2026-11-01T01:50:00-04:00",
                    "2026-11-01T01:10:00-05:00",
                    "America/New_York"
                )
            ))
        )
        .status,
        200
    );
    assert_eq!(
        projection_ids(
            &query(&f, &s, &a, "2026-11-01", "2026-11-02", "America/New_York"),
            "todo_plans"
        ),
        ["fold"]
    );
    assert_eq!(
        query(&f, &s, &a, "2018-11-04", "2018-11-05", "America/Sao_Paulo").body["error"],
        "ambiguous_range_boundary"
    );
    assert_eq!(
        query(&f, &s, &a, "2026-01-01", "2027-01-03", "UTC").body["error"],
        "invalid_date_range"
    );
    s.stop();
}
#[test]
fn planning_http_filters_share_reference_and_keep_old_sort_and_strict_query_contracts() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    let r = call(&f, &s, &a, "GET", "/todos?plan=today&time_zone=UTC", None);
    let today = r.body["reference"]["today"].as_str().unwrap();
    for (id, plan, deadline) in [
        ("z", date(today), Value::Null),
        ("A", date(today), json!({"type":"date","date":"2000-01-01"})),
        (
            "unplanned",
            Value::Null,
            json!({"type":"date","date":today}),
        ),
        ("past", date("2000-01-01"), Value::Null),
    ] {
        let mut body = create(id, id, plan);
        body["deadline"] = deadline;
        assert_eq!(call(&f, &s, &a, "POST", "/todos", Some(&body)).status, 200);
    }
    let before = f.snapshot();
    assert_eq!(
        projection_ids(
            &call(&f, &s, &a, "GET", "/todos?plan=today&time_zone=UTC", None),
            "todos"
        ),
        ["A", "z"]
    );
    assert_eq!(
        projection_ids(
            &call(
                &f,
                &s,
                &a,
                "GET",
                "/todos?plan=today&due=overdue&status=incomplete&time_zone=UTC",
                None
            ),
            "todos"
        ),
        ["A"]
    );
    assert_eq!(
        projection_ids(
            &call(
                &f,
                &s,
                &a,
                "GET",
                "/todos?plan=today&due=none&time_zone=UTC",
                None
            ),
            "todos"
        ),
        ["z"]
    );
    assert_eq!(
        projection_ids(
            &call(
                &f,
                &s,
                &a,
                "GET",
                "/todos?plan=none&due=today&time_zone=UTC",
                None
            ),
            "todos"
        ),
        ["unplanned"]
    );
    assert_eq!(
        projection_ids(&call(&f, &s, &a, "GET", "/todos", None), "todos"),
        ["A", "past", "unplanned", "z"]
    );
    assert!(f.snapshot() == before);
    for path in ["/todos?plan=today", "/todos?plan=none", "/todos?plan=all"] {
        assert_eq!(
            call(&f, &s, &a, "GET", path, None).body["error"],
            "time_zone_required"
        );
    }
    for path in [
        "/todos?plan=bad&time_zone=UTC",
        "/todos?plan=today&plan=none&time_zone=UTC",
        "/todos?plan=all&time_zone=bad",
        "/todos?plan=all&unknown=x&time_zone=UTC",
    ] {
        assert_eq!(call(&f, &s, &a, "GET", path, None).status, 400);
    }
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/todos/z/completion",
            Some(&json!({"request_id":"done","base_version":1,"completed":true}))
        )
        .status,
        200
    );
    assert_eq!(
        projection_ids(
            &call(
                &f,
                &s,
                &a,
                "GET",
                "/todos?plan=today&status=completed&time_zone=UTC",
                None
            ),
            "todos"
        ),
        ["z"]
    );
    s.stop();
}
#[test]
fn planning_strict_inputs_equivalent_retry_and_auth_generation_protocol_order() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    let original = create(
        "same",
        "one",
        interval(
            "2026-10-26T10:00:00.123456789+08:00",
            "2026-10-26T11:00:00.987654321+08:00",
            "Asia/Hong_Kong",
        ),
    );
    let first = call(&f, &s, &a, "POST", "/todos", Some(&original));
    assert_eq!(first.status, 200);
    let mut equivalent = original.clone();
    equivalent["plan"] = interval(
        "2026-10-26T02:00:00.123456789Z",
        "2026-10-26T03:00:00.987654321Z",
        "Asia/Hong_Kong",
    );
    assert!(call(&f, &s, &a, "POST", "/todos", Some(&equivalent)).body == first.body);
    equivalent["plan"]["time_zone"] = json!("UTC");
    assert_eq!(
        call(&f, &s, &a, "POST", "/todos", Some(&equivalent)).body["error"],
        "idempotency_key_reused"
    );
    let before = f.snapshot();
    for bad in [
        json!({}),
        json!({"start_at":"2026-10-26T00:00:00Z","time_zone":"UTC"}),
        interval("2026-10-26T00:00:00Z", "2026-10-26T00:00:00Z", "UTC"),
        interval("2026-10-26T00:00:00Z", "2026-10-25T00:00:00Z", "UTC"),
        interval("2026-10-26T00:00:00", "2026-10-27T00:00:00Z", "UTC"),
        interval("2026-10-26T00:00:00Z", "2026-10-27T00:00:00Z", "bad"),
        json!({"type":"all_day","start_date":"2026-10-26","end_date":"2026-10-27"}),
        json!({"start_at":"2026-10-26T00:00:00Z","end_at":"2026-10-27T00:00:00Z","time_zone":"UTC","count":2}),
    ] {
        assert_eq!(
            set(&f, &s, &a, "one", &change("invalid", 1, bad)).status,
            400
        );
    }
    for (path, body) in [
        (
            "/todos/one/plan",
            json!({"request_id":"missing","base_version":1}),
        ),
        (
            "/todos/one/details",
            json!({"request_id":"missing","base_version":1,"title":"x","completed":false,"deadline":null}),
        ),
        (
            "/todos/one/details",
            json!({"request_id":"missing","base_version":1,"title":"x","completed":false,"plan":null}),
        ),
        (
            "/todos/one",
            json!({"request_id":"old-with-new","base_version":1,"title":"x","completed":false,"deadline":null,"plan":null}),
        ),
    ] {
        assert_eq!(call(&f, &s, &a, "PUT", path, Some(&body)).status, 400);
    }
    assert!(f.snapshot() == before);
    let genid = f.generation();
    for path in ["/todos/one/plan", "/todos/one/details"] {
        let bad = "{";
        assert_eq!(
            request_headers(
                &f,
                &s.address,
                None,
                "PUT",
                path,
                Some(bad),
                (Some(&"f".repeat(64)), Some("5"))
            )
            .status,
            401
        );
        assert_eq!(
            request_headers(
                &f,
                &s.address,
                Some(&a),
                "PUT",
                path,
                Some(bad),
                (Some(&"f".repeat(64)), Some("5"))
            )
            .body["error"],
            "sync_generation_mismatch"
        );
        for protocol in [
            None,
            Some("1"),
            Some("2"),
            Some("3"),
            Some("4"),
            Some("5"),
            Some("7"),
        ] {
            assert_eq!(
                request_headers(
                    &f,
                    &s.address,
                    Some(&a),
                    "PUT",
                    path,
                    Some(bad),
                    (Some(&genid), protocol)
                )
                .body["error"],
                "sync_protocol_upgrade_required"
            );
        }
    }
    let r = call(
        &f,
        &s,
        &a,
        "POST",
        "/calendar/resolve-time",
        Some(&json!({"local":"2026-03-08T02:30:00","time_zone":"America/New_York"})),
    );
    assert_eq!(r.body["error"], "nonexistent_local_time");
    let r = call(
        &f,
        &s,
        &a,
        "POST",
        "/calendar/resolve-time",
        Some(&json!({"local":"2026-11-01T01:30:00","time_zone":"America/New_York"})),
    );
    assert_eq!(r.body["candidates"].as_array().unwrap().len(), 2);
    assert_eq!(
        request_headers(
            &f,
            &s.address,
            Some(&a),
            "POST",
            "/sync/ack",
            Some(r#"{"cursor":1}"#),
            (Some(&genid), Some("5"))
        )
        .body["error"],
        "sync_protocol_upgrade_required"
    );
    s.stop();
}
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
#[test]
fn planning_calendar_limit_counts_two_roles_of_same_todo_and_events_without_truncation() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    let mut c = f.connection();
    let tx = c.transaction().unwrap();
    for i in 0..5000 {
        tx.execute("INSERT INTO todos(id,version,deleted,title,completed,deadline,plan) VALUES(?1,1,0,'limit',0,?2,?3)",
            (format!("p-{i:05}"),r#"{"type":"date","date":"2026-10-26"}"#,date("2026-10-26").to_string())).unwrap();
    }
    tx.commit().unwrap();
    let r = query(&f, &s, &a, "2026-10-26", "2026-10-27", "UTC");
    assert_eq!(r.status, 200);
    assert_eq!(r.body["todos"].as_array().unwrap().len(), 5000);
    assert_eq!(r.body["todo_plans"].as_array().unwrap().len(), 5000);
    assert_eq!(call(&f,&s,&a,"POST","/events",Some(&json!({"request_id":"event","id":"e","base_version":0,"data":{"title":"event","time":{"type":"all_day","start_date":"2026-10-26","end_date":"2026-10-27"}}}))).status,200);
    let r = query(&f, &s, &a, "2026-10-26", "2026-10-27", "UTC");
    assert_eq!(r.body["error"], "calendar_query_limit");
    assert!(
        r.body.get("events").is_none()
            && r.body.get("todos").is_none()
            && r.body.get("todo_plans").is_none()
    );
    c.execute("UPDATE todos SET deadline=NULL", []).unwrap();
    assert_eq!(
        query(&f, &s, &a, "2026-10-26", "2026-10-27", "UTC").status,
        200
    );
    // Resource-only synthetic rows, never accepted by strict backups.
    for i in 5000..10001 {
        c.execute("INSERT INTO todos(id,version,deleted,title,completed,plan) VALUES(?1,1,0,'limit',0,?2)",(format!("p-{i:05}"),date("2026-10-26").to_string())).unwrap();
    }
    assert_eq!(
        query(&f, &s, &a, "2026-10-26", "2026-10-27", "UTC").body["error"],
        "todo_query_limit"
    );
    assert_eq!(
        call(&f, &s, &a, "GET", "/todos?plan=all&time_zone=UTC", None).body["error"],
        "todo_query_limit"
    );
    s.stop();
}
#[path = "planning_recovery.rs"]
mod recovery;
