use super::*;

#[test]
fn deadlines_strict_atomic_inputs_gate_order_and_canonical_equivalent_retry() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    let before = f.snapshot();
    for d in [
        json!({"type":"date","date":"2026-02-30"}),
        json!({"type":"date","date":"2026-10-26","time_zone":"UTC"}),
        json!({"type":"instant","at":"2026-10-26T10:00:00","time_zone":"UTC"}),
        json!({"type":"instant","at":"2026-10-26T10:00:60Z","time_zone":"UTC"}),
        json!({"type":"instant","at":"2026-10-26T10:00:00.1234567890Z","time_zone":"UTC"}),
        json!({"type":"instant","at":"2026-10-26T10:00:00Z","time_zone":"bad"}),
        json!({"type":"timed","at":"2026-10-26T10:00:00Z","time_zone":"UTC"}),
    ] {
        assert_eq!(
            call(
                &f,
                &s,
                &a,
                "POST",
                "/todos",
                Some(&create("invalid", "bad", d))
            )
            .status,
            400
        );
        assert!(f.snapshot() == before);
    }
    let original = create("same", "one", point("2026-10-26T10:00:00.123456789+08:00"));
    let first = call(&f, &s, &a, "POST", "/todos", Some(&original));
    assert_eq!(first.status, 200);
    let normalized = create("same", "one", point("2026-10-26T02:00:00.123456789Z"));
    assert!(call(&f, &s, &a, "POST", "/todos", Some(&normalized)).body == first.body);
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/todos",
            Some(&create("same", "one", Value::Null))
        )
        .body["error"],
        "idempotency_key_reused"
    );
    for (path, body) in [
        (
            "/todos/one/deadline",
            json!({"request_id":"missing","base_version":1}),
        ),
        (
            "/todos/one",
            json!({"request_id":"missing","base_version":1,"title":"x","completed":false}),
        ),
        (
            "/todos/one",
            json!({"request_id":"missing","base_version":1,"title":"x","deadline":null}),
        ),
    ] {
        assert_eq!(call(&f, &s, &a, "PUT", path, Some(&body)).status, 400);
    }
    let duplicate = r#"{"request_id":"dupe","base_version":1,"deadline":{"type":"date","date":"2026-10-26","date":"2026-10-27"}}"#;
    assert_eq!(
        request_text(
            &f,
            &s.address,
            Some(&a),
            "PUT",
            "/todos/one/deadline",
            Some(duplicate)
        )
        .status,
        400
    );
    let genid = f.generation();
    for path in [
        "/todos",
        "/todos/one",
        "/todos/one/deadline",
        "/events?start_date=bad",
        "/sync/changes",
        "/sync/ack",
    ] {
        let method = if path.ends_with("/deadline") {
            "PUT"
        } else if path == "/sync/ack" {
            "POST"
        } else {
            "GET"
        };
        let r = request_headers(
            &f,
            &s.address,
            Some(&a),
            method,
            path,
            Some("{"),
            (Some(&genid), Some("4")),
        );
        assert_eq!(r.body["error"], "sync_protocol_upgrade_required");
        let r = request_headers(
            &f,
            &s.address,
            None,
            method,
            path,
            Some("{"),
            (Some(&genid), Some("4")),
        );
        assert_eq!(r.status, 401);
    }
    s.stop();
}

#[test]
fn deadlines_result_limits_reject_partial_lists_and_calendar_total() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    // Only this disposable resource-limit fixture bypasses receipts; no backup
    // accepts it. Avoid ten thousand HTTP processes just to reach a row bound.
    let mut c = f.connection();
    let tx = c.transaction().unwrap();
    for i in 0..10_001 {
        tx.execute("INSERT INTO todos(id,version,deleted,title,completed,deadline) VALUES(?1,1,0,'resource fixture',0,?2)",
            (format!("limit-{i:05}"),date("2026-10-26").to_string())).unwrap();
    }
    tx.commit().unwrap();
    let r = call(&f, &s, &a, "GET", "/todos?due=all&time_zone=UTC", None);
    assert_eq!(r.body["error"], "todo_query_limit");
    assert!(r.body.get("todos").is_none());
    assert_eq!(
        query(&f, &s, &a, "2026-10-26", "2026-10-27", "UTC").body["error"],
        "todo_query_limit"
    );
    c.execute("DELETE FROM todos WHERE id='limit-10000'", [])
        .unwrap();
    assert_eq!(
        todo_ids(&query(&f, &s, &a, "2026-10-26", "2026-10-27", "UTC")).len(),
        10_000
    );
    assert_eq!(call(&f,&s,&a,"POST","/events",Some(&json!({"request_id":"one-event","id":"event","base_version":0,
        "data":{"title":"event","time":{"type":"all_day","start_date":"2026-10-26","end_date":"2026-10-27"}}}))).status,200);
    let r = query(&f, &s, &a, "2026-10-26", "2026-10-27", "UTC");
    assert_eq!(r.body["error"], "calendar_query_limit");
    assert!(r.body.get("events").is_none() && r.body.get("todos").is_none());
    s.stop();
}
