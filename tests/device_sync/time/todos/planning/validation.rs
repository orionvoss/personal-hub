use super::*;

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
            Some("6"),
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
