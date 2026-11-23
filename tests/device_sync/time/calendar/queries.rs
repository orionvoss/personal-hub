use super::*;

#[test]
fn calendar_categories_series_discovery_and_strict_gates() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    for extra in [
        "&categories=",
        "&categories=events,events",
        "&categories=none,events",
        "&categories=Events",
        "&categories=events,",
        "&categories=todo",
        "&q=a&q=b",
        "&categories=events&categories=events",
        "&other=1",
        "&q=%00",
        "&q=%FF",
        "&q=%",
        "&q=%2",
    ] {
        assert_eq!(query(&f, &s, &a, extra).status, 400);
    }
    assert_eq!(
        query(&f, &s, &a, &format!("&q={}", "x".repeat(257))).status,
        400
    );
    assert_eq!(
        query(&f, &s, &a, &format!("&q={}", encode(&"界".repeat(86)))).status,
        400
    );
    assert_eq!(
        query(&f, &s, &a, &format!("&q={}", "x".repeat(256))).status,
        200
    );
    for path in [
        "/event-series?limit=0",
        "/event-series?limit=101",
        "/event-series?limit=-1",
        "/event-series?limit=25&limit=25",
        "/event-series?after=",
        "/event-series?after=%FF",
        "/event-series?after=a&after=b",
        "/event-series?extra=1",
        "/event-series?q=a&q=b",
    ] {
        assert_eq!(call(&f, &s, &a, "GET", path, None).status, 400);
    }
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "GET",
            &format!("/event-series?q={}", "q".repeat(257)),
            None
        )
        .status,
        400
    );
    assert_http_gates(
        &f,
        &s,
        &a,
        &[
            ("GET", "/events?bad=1", None),
            ("GET", "/event-series?limit=bad", None),
            (
                "POST",
                "/event-series/%FF/instances/bad/restore",
                Some(r#"{"unknown":true}"#),
            ),
        ],
    );
    for (method, path, body) in [
        ("GET", "/event-series/unknown/exceptions?extra=1", None),
        ("GET", "/event-series/unknown/exceptions?q=%FF", None),
        (
            "POST",
            "/event-series/unknown/instances/0/restore?extra=1",
            Some(op("extra", 1)),
        ),
    ] {
        assert_eq!(call(&f, &s, &a, method, path, body.as_ref()).status, 400);
        assert_eq!(
            request(&f, &s.address, None, method, path, body.as_ref()).status,
            401
        );
    }
    let valid = op("r", 1);
    for bad in [
        json!({"request_id":"r","base_version":1,"data":null}),
        json!({"request_id":"r","base_version":-1}),
    ] {
        assert_eq!(restore(&f, &s, &a, "unknown", 0, &bad).status, 400);
    }
    assert_eq!(
        restore(&f, &s, &a, "unknown", 4_000_000, &valid).status,
        400
    );

    for id in ["a-cancelled", "b-moved", "c-outside"] {
        assert_eq!(series(&f, &s, &a, id, 1).status, 200);
    }
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/event-series/a-cancelled/instances/0",
            Some(&op("cancel", 1))
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/event-series/b-moved/instances/0",
            Some(
                &json!({"request_id":"move-b","base_version":1,"data":data("far away","2028-01-01")})
            )
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/event-series/c-outside",
            Some(&json!({"request_id":"group","base_version":1,"data":data("future","2030-01-01"),"rule":rule(1)}))
        )
        .status,
        200
    );
    assert!(ids(&query(&f, &s, &a, "").body, "events").is_empty());
    let first = call(&f, &s, &a, "GET", "/event-series?limit=2", None);
    assert_eq!(ids(&first.body, "series"), ["a-cancelled", "b-moved"]);
    assert_eq!(first.body["has_more"], true);
    assert!(first.body["series"][0].get("data").is_none());
    assert_eq!(first.body["series"][0]["exception_count"], 1);
    let next = call(
        &f,
        &s,
        &a,
        "GET",
        "/event-series?limit=2&after=b-moved",
        None,
    );
    assert_eq!(ids(&next.body, "series"), ["c-outside"]);
    assert_eq!(next.body["has_more"], false);
    let found = call(&f, &s, &a, "GET", "/event-series?q=MOVED", None);
    assert_eq!(ids(&found.body, "series"), ["b-moved"]);
    assert!(
        ids(
            &call(&f, &s, &a, "GET", "/event-series?q=far%20away", None).body,
            "series"
        )
        .is_empty()
    );
    let ex = call(&f, &s, &a, "GET", "/event-series/b-moved/exceptions", None);
    assert_eq!(ex.body["positions"][0]["nominal_date"], "2026-10-25");
    assert_eq!(
        ex.body["positions"][0]["default_time"]["start_date"],
        "2026-10-25"
    );
    assert_eq!(
        ex.body["series"]["data"]["exceptions"][0]["data"]["time"]["start_date"],
        "2028-01-01"
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/event-series/a-cancelled",
            Some(&op("delete", 2))
        )
        .status,
        200
    );
    assert!(
        !ids(
            &call(&f, &s, &a, "GET", "/event-series", None).body,
            "series"
        )
        .contains(&"a-cancelled".to_owned())
    );

    let mut event = data("Alpha 中文 Ä %_", "2026-10-26");
    event["description"] = json!("Room  NEEDLE");
    event["location"] = json!("Desk");
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/events",
            Some(&json!({"request_id":"single","id":"single","base_version":0,"data":event}))
        )
        .status,
        200
    );
    assert_eq!(series(&f, &s, &a, "rec", 3).status, 200);
    let moved = data("Moved only", "2026-10-28");
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/event-series/rec/instances/1",
            Some(&json!({"request_id":"move","base_version":1,"data":moved}))
        )
        .status,
        200
    );
    assert_eq!(call(&f,&s,&a,"POST","/todos",Some(&json!({"request_id":"todo","id":"todo","base_version":0,"title":"needle Todo",
        "deadline":{"type":"date","date":"2026-10-26"},"plan":{"start_at":"2026-10-26T01:00:00.123456789Z","end_at":"2026-10-26T02:00:00.987654321Z","time_zone":"UTC"}}))).status,200);
    let original = query(&f, &s, &a, "");
    let explicit = query(
        &f,
        &s,
        &a,
        "&categories=events,todo_plans,todo_deadlines&q=",
    );
    assert!(original.body == explicit.body);
    assert_eq!(ids(&original.body, "events").len(), 4);
    for (category, ev, plans, due) in [
        ("none", 0, 0, 0),
        ("events", 4, 0, 0),
        ("todo_plans", 0, 1, 0),
        ("todo_deadlines", 0, 0, 1),
        ("events,todo_plans", 4, 1, 0),
        ("events,todo_deadlines", 4, 0, 1),
        ("todo_plans,todo_deadlines", 0, 1, 1),
    ] {
        let r = query(&f, &s, &a, &format!("&categories={category}"));
        assert_eq!(r.status, 200);
        assert_eq!(
            (
                ids(&r.body, "events").len(),
                ids(&r.body, "todo_plans").len(),
                ids(&r.body, "todos").len()
            ),
            (ev, plans, due)
        );
    }
    let needle = query(&f, &s, &a, "&q=NeEdLe");
    assert_eq!(
        ids(&needle.body, "events"),
        ["s:rec:0", "single", "s:rec:2"]
    );
    assert_eq!(
        needle.body["todos"][0]["id"],
        needle.body["todo_plans"][0]["id"]
    );
    assert_eq!(
        needle.body["todos"][0]["version"],
        needle.body["todo_plans"][0]["version"]
    );
    let only = query(&f, &s, &a, "&q=moved&categories=events");
    assert_eq!(ids(&only.body, "events"), ["s:rec:1"]);
    assert_eq!(only.body["events"][0]["nominal_date"], "2026-10-26");
    let outside = call(
        &f,
        &s,
        &a,
        "GET",
        "/events?start_date=2026-10-26&end_date=2026-10-27&time_zone=UTC&q=moved",
        None,
    );
    assert!(ids(&outside.body, "events").is_empty());
    for (q, count) in [
        ("中文", 1),
        ("Ä", 1),
        ("ä", 0),
        ("%_", 1),
        ("room  needle", 1),
        ("room needle", 0),
        ("unknown", 0),
        ("desk", 1),
    ] {
        let r = query(&f, &s, &a, &format!("&q={}", encode(q)));
        assert_eq!(r.status, 200);
        assert_eq!(ids(&r.body, "events").len(), count);
    }
    assert!(query(&f, &s, &a, &format!("&q={}", encode(" \u{3000}NEEDLE\n"))).body == needle.body);
    let snap = f.snapshot();
    query(&f, &s, &a, "&categories=none&q=no-result");
    assert!(snap == f.snapshot());
    s.stop();
}

#[test]
fn calendar_search_filters_before_limits_and_work_budget_fails_whole_query() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    let c = f.connection();
    c.execute(
        "WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<5001)
        INSERT INTO todos(id,version,deleted,title,completed,deadline,plan) SELECT printf('t-%05d',x),1,0,'needle',0,?1,?2 FROM n",
        (
            json!({"type":"date","date":"2026-10-26"}).to_string(),
            json!({"start_at":"2026-10-26T01:00:00.000000000Z","end_at":"2026-10-26T02:00:00.000000000Z","time_zone":"UTC"}).to_string(),
        ),
    )
    .unwrap();
    assert_eq!(
        query(&f, &s, &a, "&q=needle").body["error"],
        "calendar_query_limit"
    );
    assert_eq!(
        query(&f, &s, &a, "&categories=todo_plans&q=needle").status,
        200
    );
    c.execute(
        "WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<150)
        INSERT INTO calendar_series(id,version,deleted,data) SELECT printf('s-%04d',x),1,0,?1 FROM n",
        [json!({"event":data("none","2026-01-01"),"rule":rule(1000),"exceptions":[]}).to_string()],
    )
    .unwrap();
    let r = call(
        &f,
        &s,
        &a,
        "GET",
        "/events?start_date=2026-01-01&end_date=2027-01-01&time_zone=UTC&q=not-present",
        None,
    );
    assert_eq!(r.body["error"], "recurrence_query_limit");

    c.execute_batch("DELETE FROM todos; DELETE FROM calendar_series;")
        .unwrap();
    c.execute(
        "WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<10002)
        INSERT INTO events(id,version,deleted,data) SELECT printf('e-%05d',x),1,0,json_set(?1,'$.title',CASE WHEN x=10002 THEN 'last needle' ELSE 'other' END) FROM n",
        [data("other", "2026-10-26").to_string()],
    )
    .unwrap();
    assert_eq!(query(&f, &s, &a, "").status, 400);
    let r = query(&f, &s, &a, "&q=needle");
    assert_eq!(r.status, 200);
    assert_eq!(ids(&r.body, "events"), ["e-10002"]);
    c.execute(
        "WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<10002)
        INSERT INTO todos(id,version,deleted,title,completed,deadline,plan) SELECT printf('t-%05d',x),1,0,
        CASE WHEN x=10002 THEN 'last needle' ELSE 'other' END,0,?1,?2 FROM n",
        (
            json!({"type":"date","date":"2026-10-26"}).to_string(),
            json!({"start_at":"2026-10-26T01:00:00.000000000Z","end_at":"2026-10-26T02:00:00.000000000Z","time_zone":"UTC"}).to_string(),
        ),
    )
    .unwrap();
    for category in ["todo_plans", "todo_deadlines"] {
        assert_eq!(
            query(&f, &s, &a, &format!("&categories={category}")).status,
            400
        );
        let r = query(&f, &s, &a, &format!("&categories={category}&q=needle"));
        assert_eq!(r.status, 200);
        assert_eq!(
            ids(
                &r.body,
                if category == "todo_plans" {
                    "todo_plans"
                } else {
                    "todos"
                }
            ),
            ["t-10002"]
        );
    }
    c.execute(
        "WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<1001)
        INSERT INTO calendar_series(id,version,deleted,data) SELECT printf('s-%04d',x),1,0,?1 FROM n",
        [json!({"event":data("none","2026-10-26"),"rule":rule(3),"exceptions":[]}).to_string()],
    )
    .unwrap();
    assert_eq!(query(&f, &s, &a, "&categories=none").status, 200);
    assert_eq!(
        query(&f, &s, &a, "&categories=todo_plans&q=needle").status,
        200
    );
    assert_eq!(
        query(&f, &s, &a, "&categories=events&q=impossible").body["error"],
        "recurrence_query_limit"
    );
    s.stop();
}
