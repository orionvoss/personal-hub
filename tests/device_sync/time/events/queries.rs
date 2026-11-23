use super::*;

#[test]
fn calendar_strict_inputs_gates_and_range_queries() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    for title in ["", " \t\n", "\u{2003}\u{3000}", "nul\0text"] {
        let mut d = standard();
        d["title"] = json!(title);
        assert_eq!(post(&f, &s, &a, &create("bad", "bad", d)).status, 400);
    }
    for (field, text) in [
        ("title", "a".repeat(1025)),
        ("title", "🦀".repeat(257)),
        ("description", "x".repeat(8193)),
        ("location", "中".repeat(342)),
    ] {
        let mut d = standard();
        d[field] = json!(text);
        assert_eq!(post(&f, &s, &a, &create("bad", "bad", d)).status, 400);
    }
    let mut exact = standard();
    exact["title"] = json!("🦀".repeat(256));
    exact["description"] = json!("x".repeat(8192));
    exact["location"] = json!("a".repeat(1024));
    let initial = create("exact", "exact", exact.clone());
    assert_eq!(post(&f, &s, &a, &initial).status, 200);
    assert!(
        call(&f, &s, &a, "GET", "/events/exact", None).body["event"]["data"]["title"]
            == exact["title"]
    );
    for time in [
        all_day("2026-02-29", "2026-03-01"),
        all_day("2026-10-24", "2026-10-24"),
        timed("2026-10-24T10:00:00Z", "2026-10-24T09:00:00Z", "UTC"),
        timed("2026-10-24T10:00:00", "2026-10-24T11:00:00Z", "UTC"),
        timed("2026-10-24T10:00:00Z", "2026-10-24T11:00:00Z", "Unknown"),
        json!({"type":"all_day","start_date":"2026-10-24","end_date":"2026-10-25","start_at":"ignored"}),
        json!({"type":"timed","start_at":"2026-10-24T10:00:00Z","end_at":"2026-10-24T11:00:00Z","time_zone":"UTC","end_date":"ignored"}),
    ] {
        assert_eq!(
            post(&f, &s, &a, &create("bad", "bad", data(time))).status,
            400
        );
    }
    for body in [
        create("", "bad", standard()),
        create("bad", "bad.id", standard()),
        create("bad", &"a".repeat(65), standard()),
        json!({"request_id":"bad","id":"bad","base_version":0.5,"data":standard()}),
        json!({"request_id":"bad","id":"bad","base_version":0,"data":standard(),"device_id":"B"}),
        json!({"request_id":"bad","id":"bad","base_version":0,"data":{"title":2,"time":all_day("2026-10-24","2026-10-25")}}),
        json!({"request_id":"bad","id":"bad","base_version":0,"data":{"title":"valid","location":false,"time":all_day("2026-10-24","2026-10-25")}}),
    ] {
        assert_eq!(post(&f, &s, &a, &body).status, 400);
    }
    for raw in [
        r#"{"request_id":"x","request_id":"y","id":"x","base_version":0,"data":{}}"#,
        r#"{"request_id":"x","id":"x","base_version":0,"data":{"title":"ok","title":"other","time":{"type":"all_day","start_date":"2026-10-24","end_date":"2026-10-25"}}}"#,
        r#"{"request_id":"x","id":"x","base_version":0,"data":{"title":"\ud800"}}"#,
        "{}",
        "[]",
        "null",
    ] {
        assert_eq!(
            request_text(&f, &s.address, Some(&a), "POST", "/events", Some(raw)).status,
            400
        );
    }
    for path in ["/events/bad.id", "/events/%FF"] {
        assert_eq!(call(&f, &s, &a, "GET", path, None).status, 400);
    }
    assert_eq!(call(&f, &s, &a, "GET", "/events/missing", None).status, 404);
    let before = f.snapshot();
    assert_http_gates(
        &f,
        &s,
        &a,
        &[
            ("GET", "/events/exact", None),
            ("GET", "/events/%FF", None),
            ("GET", "/events?bad=1", None),
            ("POST", "/events", Some(&initial.to_string())),
            (
                "PUT",
                "/events/exact",
                Some(&replace("edit", 1, standard()).to_string()),
            ),
            (
                "DELETE",
                "/events/exact",
                Some(&remove("delete", 1).to_string()),
            ),
            (
                "POST",
                "/calendar/resolve-time",
                Some(r#"{"local":"bad","time_zone":"UTC"}"#),
            ),
            ("GET", "/sync/changes", None),
            ("POST", "/sync/ack", Some(r#"{"cursor":1}"#)),
            (
                "POST",
                "/sync/push",
                Some(&put("blocked", "record", 0, "fixture").to_string()),
            ),
            ("GET", "/todos", None),
        ],
    );
    for method in ["PUT", "DELETE"] {
        assert_eq!(
            call(&f, &s, &a, method, "/events/%FF", Some(&remove("bad", 1))).body["error"],
            "invalid_event_id"
        );
    }
    assert!(f.snapshot() == before);
    assert_eq!(
        drop_event(&f, &s, &a, "exact", &remove("cleanup-exact", 1)).status,
        200
    );

    for (id, time) in [
        ("all", all_day("2026-10-23", "2026-10-26")),
        (
            "prior",
            timed(
                "2026-10-23T23:00:00+08:00",
                "2026-10-24T01:00:00+08:00",
                "Asia/Hong_Kong",
            ),
        ),
        (
            "covers",
            timed("2026-10-01T00:00:00Z", "2026-11-01T00:00:00Z", "UTC"),
        ),
        (
            "overlap-a",
            timed(
                "2026-10-24T10:00:00+08:00",
                "2026-10-24T11:00:00+08:00",
                "Asia/Hong_Kong",
            ),
        ),
        (
            "overlap-b",
            timed(
                "2026-10-24T10:00:00+08:00",
                "2026-10-24T12:00:00+08:00",
                "Asia/Hong_Kong",
            ),
        ),
        (
            "end-boundary",
            timed(
                "2026-10-23T10:00:00+08:00",
                "2026-10-24T00:00:00+08:00",
                "Asia/Hong_Kong",
            ),
        ),
        (
            "start-boundary",
            timed(
                "2026-10-25T00:00:00+08:00",
                "2026-10-25T01:00:00+08:00",
                "Asia/Hong_Kong",
            ),
        ),
        (
            "nano",
            timed(
                "2026-10-23T23:00:00+08:00",
                "2026-10-24T00:00:00.000000001+08:00",
                "Asia/Hong_Kong",
            ),
        ),
        ("year", all_day("2026-12-31", "2027-01-03")),
        ("leap", all_day("2024-02-29", "2024-03-02")),
    ] {
        assert_eq!(post(&f, &s, &a, &create(id, id, data(time))).status, 200);
    }
    let r = query(&f, &s, &a, "2026-10-24", "2026-10-25", "Asia/Hong_Kong");
    assert_eq!(r.status, 200);
    assert!(ids(&r) == vec!["all", "covers", "nano", "prior", "overlap-a", "overlap-b"]);
    assert!(query(&f, &s, &a, "2026-10-24", "2026-10-25", "Asia/Hong_Kong").body == r.body);
    let utc = query(&f, &s, &a, "2026-10-24", "2026-10-25", "UTC");
    assert!(ids(&utc) == vec!["all", "covers", "overlap-a", "overlap-b", "start-boundary"]);
    for zone in [
        "UTC",
        "Asia/Hong_Kong",
        "America/New_York",
        "Pacific/Auckland",
    ] {
        assert!(ids(&query(&f, &s, &a, "2027-01-01", "2027-01-02", zone)) == vec!["year"]);
        assert!(ids(&query(&f, &s, &a, "2024-02-29", "2024-03-01", zone)) == vec!["leap"]);
    }
    assert!(ids(&query(&f, &s, &a, "2027-01-03", "2027-01-04", "UTC")).is_empty());
    assert_eq!(
        query(&f, &s, &a, "2024-01-01", "2025-01-01", "UTC").status,
        200
    );
    for (start, end, zone) in [
        ("2026-02-29", "2026-03-02", "UTC"),
        ("2026-10-24", "2026-10-24", "UTC"),
        ("2026-10-25", "2026-10-24", "UTC"),
        ("2024-01-01", "2025-01-02", "UTC"),
        ("2026-10-24", "2026-10-25", "Unknown/Zone"),
        ("2011-12-30", "2011-12-31", "Pacific/Apia"),
    ] {
        assert_eq!(query(&f, &s, &a, start, end, zone).status, 400);
    }
    for path in [
        "/events",
        "/events?start_date=2026-10-24&start_date=2026-10-25&end_date=2026-10-26&time_zone=UTC",
        "/events?start_date=2026-10-24&end_date=2026-10-26&time_zone=UTC&limit=1",
    ] {
        assert_eq!(call(&f, &s, &a, "GET", path, None).status, 400);
    }
    // A DST day is 23/25 hours; explicit offsets remain distinct time points.
    let gap = call(
        &f,
        &s,
        &a,
        "POST",
        "/calendar/resolve-time",
        Some(&json!({"local":"2026-03-08T02:30","time_zone":"America/New_York"})),
    );
    assert_eq!(gap.body["error"], "nonexistent_local_time");
    let fold = call(
        &f,
        &s,
        &a,
        "POST",
        "/calendar/resolve-time",
        Some(&json!({"local":"2026-11-01T01:30","time_zone":"America/New_York"})),
    );
    assert_eq!(fold.status, 200);
    assert_eq!(fold.body["candidates"].as_array().unwrap().len(), 2);
    let time = timed(
        fold.body["candidates"][0]["instant"].as_str().unwrap(),
        fold.body["candidates"][1]["instant"].as_str().unwrap(),
        "America/New_York",
    );
    assert_eq!(
        post(&f, &s, &a, &create("fold", "fold", data(time))).status,
        200
    );
    assert!(
        ids(&query(
            &f,
            &s,
            &a,
            "2026-11-01",
            "2026-11-02",
            "America/New_York"
        )) == vec!["fold"]
    );
    assert!(f.admin(&["device", "revoke", "A"]).status.success());
    assert_eq!(post(&f, &s, &a, &initial).status, 401);
    assert_eq!(call(&f, &s, &a, "GET", "/events/all", None).status, 401);
    assert_eq!(call(&f, &s, &b, "GET", "/events/all", None).status, 200);
    s.stop();
}
