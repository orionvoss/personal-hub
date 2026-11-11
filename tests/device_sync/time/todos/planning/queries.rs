use super::*;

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
