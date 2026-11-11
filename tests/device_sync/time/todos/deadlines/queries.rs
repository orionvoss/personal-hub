use super::*;

#[test]
fn deadlines_http_filters_use_server_reference_and_strict_query_and_status_semantics() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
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
    s.stop();
}

#[test]
fn deadlines_range_half_open_dst_nanosecond_id_order_and_mixed_events() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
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
    s.stop();
}
