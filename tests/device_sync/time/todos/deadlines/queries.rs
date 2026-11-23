use super::*;

#[test]
fn deadlines_inputs_gates_filters_ranges_and_limits() {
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
    assert_http_gates(
        &f,
        &s,
        &a,
        &[
            ("GET", "/todos", None),
            ("GET", "/todos/one", None),
            ("PUT", "/todos/one/deadline", Some("{")),
            ("GET", "/events?start_date=bad", None),
            ("POST", "/sync/ack", Some("{")),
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

    let reference = call(&f, &s, &a, "GET", "/todos?due=today&time_zone=UTC", None);
    assert_eq!(reference.status, 200);
    let today = reference.body["reference"]["today"].as_str().unwrap();
    let now = reference.body["reference"]["as_of"].as_str().unwrap();
    let day = chrono::NaiveDate::parse_from_str(today, "%Y-%m-%d").unwrap();
    let yesterday = day.pred_opt().unwrap().to_string();
    let tomorrow = day.succ_opt().unwrap().to_string();
    for (id, deadline) in [
        ("a", date(today)),
        ("b", point(now)),
        ("c", date(&tomorrow)),
        ("d", Value::Null),
        ("e", date(&yesterday)),
    ] {
        assert_eq!(
            call(
                &f,
                &s,
                &a,
                "POST",
                "/todos",
                Some(&create(id, id, deadline))
            )
            .status,
            200
        );
    }
    assert_eq!(
        todo_ids(&call(
            &f,
            &s,
            &a,
            "GET",
            "/todos?due=today&time_zone=UTC",
            None
        )),
        ["a", "b"]
    );
    assert_eq!(
        todo_ids(&call(
            &f,
            &s,
            &a,
            "GET",
            "/todos?due=overdue&time_zone=UTC",
            None
        )),
        ["e", "b"]
    );
    assert_eq!(
        todo_ids(&call(
            &f,
            &s,
            &a,
            "GET",
            "/todos?due=future&time_zone=UTC",
            None
        )),
        ["c"]
    );
    assert_eq!(
        todo_ids(&call(
            &f,
            &s,
            &a,
            "GET",
            "/todos?due=none&time_zone=UTC",
            None
        )),
        ["d"]
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/todos/b/completion",
            Some(&json!({"request_id":"done","base_version":1,"completed":true}))
        )
        .status,
        200
    );
    assert!(
        todo_ids(&call(
            &f,
            &s,
            &a,
            "GET",
            "/todos?due=overdue&status=completed&time_zone=UTC",
            None
        ))
        .is_empty()
    );
    assert_eq!(
        todo_ids(&call(
            &f,
            &s,
            &a,
            "GET",
            "/todos?due=today&status=completed&time_zone=UTC",
            None
        )),
        ["b"]
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/todos/b/completion",
            Some(&json!({"request_id":"undone","base_version":2,"completed":false}))
        )
        .status,
        200
    );
    assert_eq!(
        todo_ids(&call(
            &f,
            &s,
            &a,
            "GET",
            "/todos?due=overdue&status=incomplete&time_zone=UTC",
            None
        )),
        ["e", "b"]
    );
    let before = f.snapshot();
    for path in [
        "/todos?due=today",
        "/todos?due=bad&time_zone=UTC",
        "/todos?due=none&due=all&time_zone=UTC",
        "/todos?time_zone=invalid",
        "/todos?due=all&time_zone=UTC&as_of=2026-01-01T00:00:00Z",
    ] {
        assert_eq!(call(&f, &s, &a, "GET", path, None).status, 400);
    }
    assert!(before == f.snapshot());
    for (id, ver) in [("a", 1), ("b", 3), ("c", 1), ("d", 1), ("e", 1)] {
        assert_eq!(
            call(
                &f,
                &s,
                &a,
                "DELETE",
                &format!("/todos/{id}"),
                Some(&json!({"request_id":format!("clean-{id}"),"base_version":ver}))
            )
            .status,
            200
        );
    }

    for (id, d) in [
        ("date", date("2026-11-01")),
        ("before", point("2026-11-01T03:59:59.999999999Z")),
        ("left", point("2026-11-01T04:00:00Z")),
        ("tie-a", point("2026-11-01T05:30:00.000000001Z")),
        ("tie-b", point("2026-11-01T05:30:00.000000001Z")),
        ("fold", point("2026-11-01T06:30:00Z")),
        ("last", point("2026-11-02T04:59:59.999999999Z")),
        ("right", point("2026-11-02T05:00:00Z")),
        ("none", Value::Null),
    ] {
        assert_eq!(
            call(&f, &s, &a, "POST", "/todos", Some(&create(id, id, d))).status,
            200
        );
    }
    let result = query(&f, &s, &a, "2026-11-01", "2026-11-02", "America/New_York");
    assert_eq!(
        todo_ids(&result),
        ["date", "left", "tie-a", "tie-b", "fold", "last"]
    );
    assert_eq!(
        todo_ids(&query(&f, &s, &a, "2026-11-01", "2026-11-02", "UTC")),
        ["date", "before", "left", "tie-a", "tie-b", "fold"]
    );
    let data = json!({"title":"event","time":{"type":"all_day","start_date":"2026-11-01","end_date":"2026-11-02"}});
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/events",
            Some(&json!({"request_id":"event","id":"date","base_version":0,"data":data}))
        )
        .status,
        200
    );
    let series = json!({"request_id":"series","id":"date","base_version":0,"data":data,"rule":{"frequency":"daily","interval":1,"weekdays":[],"ending":{"type":"count","count":2}}});
    assert_eq!(
        call(&f, &s, &a, "POST", "/event-series", Some(&series)).status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/event-series/date/instances/1",
            Some(&json!({"request_id":"cancel","base_version":1}))
        )
        .status,
        200
    );
    let result = query(&f, &s, &a, "2026-11-01", "2026-11-02", "America/New_York");
    assert_eq!(result.body["events"].as_array().unwrap().len(), 2);
    assert_eq!(
        todo_ids(&result),
        ["date", "left", "tie-a", "tie-b", "fold", "last"]
    );
    assert_eq!(
        query(&f, &s, &a, "2011-12-30", "2011-12-31", "Pacific/Apia").body["error"],
        "ambiguous_range_boundary"
    );

    // Disposable resource-limit rows bypass receipts to verify query caps cleanly.
    let c = f.connection();
    c.execute(
        "WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<10001)
        INSERT INTO todos(id,version,deleted,title,completed,deadline) SELECT printf('limit-%05d',x),1,0,'resource fixture',0,?1 FROM n",
        [date("2026-10-26").to_string()],
    )
    .unwrap();
    let r = call(&f, &s, &a, "GET", "/todos?due=all&time_zone=UTC", None);
    assert_eq!(r.body["error"], "todo_query_limit");
    assert!(r.body.get("todos").is_none());
    assert_eq!(
        query(&f, &s, &a, "2026-10-26", "2026-10-27", "UTC").body["error"],
        "todo_query_limit"
    );
    c.execute("DELETE FROM todos WHERE id='limit-10001'", [])
        .unwrap();
    assert_eq!(
        todo_ids(&query(&f, &s, &a, "2026-10-26", "2026-10-27", "UTC")).len(),
        10_000
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/events",
            Some(&json!({"request_id":"one-event","id":"event","base_version":0,
                "data":{"title":"event","time":{"type":"all_day","start_date":"2026-10-26","end_date":"2026-10-27"}}}))
        )
        .status,
        200
    );
    let r = query(&f, &s, &a, "2026-10-26", "2026-10-27", "UTC");
    assert_eq!(r.body["error"], "calendar_query_limit");
    assert!(r.body.get("events").is_none() && r.body.get("todos").is_none());
    s.stop();
}
