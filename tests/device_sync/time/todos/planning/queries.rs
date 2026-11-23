use super::*;

#[test]
fn planning_inputs_gates_overlap_filters_and_limits() {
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
    assert_http_gates(
        &f,
        &s,
        &a,
        &[
            ("PUT", "/todos/one/plan", Some("{")),
            ("PUT", "/todos/one/details", Some("{")),
            ("POST", "/sync/ack", Some(r#"{"cursor":1}"#)),
        ],
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/todos/one",
            Some(&json!({"request_id":"cleanup-one","base_version":1}))
        )
        .status,
        200
    );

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
    for id in ["left", "into", "z", "A", "right", "nano", "fold"] {
        assert_eq!(
            call(
                &f,
                &s,
                &a,
                "DELETE",
                &format!("/todos/{id}"),
                Some(&json!({"request_id":format!("clean1-{id}"),"base_version":1}))
            )
            .status,
            200
        );
    }

    let r = call(&f, &s, &a, "GET", "/todos?plan=today&time_zone=UTC", None);
    let today = r.body["reference"]["today"].as_str().unwrap();
    for (id, plan, deadline) in [
        ("z2", date(today), Value::Null),
        (
            "A2",
            date(today),
            json!({"type":"date","date":"2000-01-01"}),
        ),
        (
            "unplanned",
            Value::Null,
            json!({"type":"date","date":today}),
        ),
        ("past", date("2000-01-01"), Value::Null),
    ] {
        let mut body = create(&format!("p-{id}"), id, plan);
        body["deadline"] = deadline;
        assert_eq!(call(&f, &s, &a, "POST", "/todos", Some(&body)).status, 200);
    }
    let before = f.snapshot();
    assert_eq!(
        projection_ids(
            &call(&f, &s, &a, "GET", "/todos?plan=today&time_zone=UTC", None),
            "todos"
        ),
        ["A2", "z2"]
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
        ["A2"]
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
        ["z2"]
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
        ["A2", "past", "unplanned", "z2"]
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
            "/todos/z2/completion",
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
        ["z2"]
    );
    for (id, ver) in [("z2", 2), ("A2", 1), ("unplanned", 1), ("past", 1)] {
        assert_eq!(
            call(
                &f,
                &s,
                &a,
                "DELETE",
                &format!("/todos/{id}"),
                Some(&json!({"request_id":format!("clean2-{id}"),"base_version":ver}))
            )
            .status,
            200
        );
    }

    // Disposable resource-limit rows verify two-role calendar totals cleanly.
    let c = f.connection();
    c.execute(
        "WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<5000)
        INSERT INTO todos(id,version,deleted,title,completed,deadline,plan) SELECT printf('p-%05d',x),1,0,'limit',0,?1,?2 FROM n",
        (
            r#"{"type":"date","date":"2026-10-26"}"#,
            date("2026-10-26").to_string(),
        ),
    )
    .unwrap();
    let r = query(&f, &s, &a, "2026-10-26", "2026-10-27", "UTC");
    assert_eq!(r.status, 200);
    assert_eq!(r.body["todos"].as_array().unwrap().len(), 5000);
    assert_eq!(r.body["todo_plans"].as_array().unwrap().len(), 5000);
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/events",
            Some(&json!({"request_id":"event","id":"e","base_version":0,"data":{"title":"event","time":{"type":"all_day","start_date":"2026-10-26","end_date":"2026-10-27"}}}))
        )
        .status,
        200
    );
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
    c.execute(
        "WITH RECURSIVE n(x) AS (VALUES(5001) UNION ALL SELECT x+1 FROM n WHERE x<10001)
        INSERT INTO todos(id,version,deleted,title,completed,plan) SELECT printf('p-%05d',x),1,0,'limit',0,?1 FROM n",
        [date("2026-10-26").to_string()],
    )
    .unwrap();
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
