use super::*;

#[test]
fn calendar_strict_values_utf8_fields_and_auth_generation_protocol_precedence() {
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
    let generation = f.generation();
    for (method, path, body) in [
        ("GET", "/events/exact", None),
        ("GET", "/events/%FF", None),
        ("GET", "/events?bad=1", None),
        ("POST", "/events", Some(initial.clone())),
        ("PUT", "/events/exact", Some(replace("edit", 1, standard()))),
        ("DELETE", "/events/exact", Some(remove("delete", 1))),
        (
            "POST",
            "/calendar/resolve-time",
            Some(json!({"local":"bad","time_zone":"UTC"})),
        ),
        ("GET", "/sync/changes", None),
        ("POST", "/sync/ack", Some(json!({"cursor":1}))),
        (
            "POST",
            "/sync/push",
            Some(put("blocked", "record", 0, "fixture")),
        ),
        ("GET", "/todos", None),
    ] {
        let body = body.map(|v| v.to_string());
        assert_eq!(
            request_headers(
                &f,
                &s.address,
                None,
                method,
                path,
                body.as_deref(),
                (None, None)
            )
            .status,
            401
        );
        assert_eq!(
            request_headers(
                &f,
                &s.address,
                Some(&a),
                method,
                path,
                body.as_deref(),
                (None, None)
            )
            .body["error"],
            "sync_generation_required"
        );
        assert_eq!(
            request_headers(
                &f,
                &s.address,
                Some(&a),
                method,
                path,
                body.as_deref(),
                (Some(&"f".repeat(64)), Some("2"))
            )
            .body["error"],
            "sync_generation_mismatch"
        );
        for protocol in [
            None,
            Some("2"),
            Some("1"),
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
                    method,
                    path,
                    body.as_deref(),
                    (Some(&generation), protocol)
                )
                .body["error"],
                "sync_protocol_upgrade_required"
            );
        }
    }
    for method in ["PUT", "DELETE"] {
        assert_eq!(
            call(&f, &s, &a, method, "/events/%FF", Some(&remove("bad", 1))).body["error"],
            "invalid_event_id"
        );
    }
    assert!(f.snapshot() == before);
    assert!(f.admin(&["device", "revoke", "A"]).status.success());
    assert_eq!(post(&f, &s, &a, &initial).status, 401);
    assert_eq!(call(&f, &s, &a, "GET", "/events/exact", None).status, 401);
    assert_eq!(call(&f, &s, &b, "GET", "/events/exact", None).status, 200);
    s.stop();
}
