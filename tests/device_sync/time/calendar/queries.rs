use super::*;

#[test]
fn calendar_categories_keyword_combinations_preserve_default_and_effective_instances() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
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
    // Read filters never alter authority, global history, versions or receipts.
    let before = f.snapshot();
    query(&f, &s, &a, "&categories=none&q=no-result");
    assert!(before == f.snapshot());
    s.stop();
}
#[test]
fn calendar_query_strict_duplicate_unknown_lengths_and_gate_order() {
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
    for (method, path, body) in [
        ("GET", "/events?bad=1", None),
        ("GET", "/event-series?limit=bad", None),
        (
            "POST",
            "/event-series/%FF/instances/bad/restore",
            Some(json!({"unknown":true})),
        ),
    ] {
        assert_eq!(
            request(&f, &s.address, None, method, path, body.as_ref()).status,
            401
        );
        let wrong = "f".repeat(64);
        assert_eq!(
            request_text_generation(
                &f,
                &s.address,
                Some(&a),
                method,
                path,
                body.as_ref().map(Value::to_string).as_deref(),
                Some(&wrong)
            )
            .body["error"],
            "sync_generation_mismatch"
        );
    }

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
    s.stop();
}
