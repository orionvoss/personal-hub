use super::*;

#[test]
fn recurrence_strict_input_gates_and_explicit_result_and_series_limits() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    let generation = f.generation();
    for (method, path, body) in [
        ("POST", "/event-series", Some("bad")),
        ("GET", "/event-series/%FF", None),
        ("PUT", "/event-series/one/instances/bad", Some("bad")),
    ] {
        assert_eq!(
            request_text_generation(&f, &s.address, None, method, path, body, Some(&generation))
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
                body,
                (Some(&"f".repeat(64)), Some("3"))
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
                    method,
                    path,
                    body,
                    (Some(&generation), protocol)
                )
                .body["error"],
                "sync_protocol_upgrade_required"
            );
        }
    }
    for r in [
        rule("daily", 0, json!({"type":"never"})),
        rule("daily", 1001, json!({"type":"never"})),
        rule("daily", 1, json!({"type":"count","count":0})),
        rule("daily", 1, json!({"type":"count","count":1000001})),
        rule("daily", 1, json!({"type":"until","date":"2026-10-24"})),
        json!({"frequency":"weekly","interval":1,"weekdays":[1,1],"ending":{"type":"never"}}),
        json!({"frequency":"weekly","interval":1,"weekdays":[1],"ending":{"type":"never"}}),
        json!({"frequency":"daily","interval":1,"weekdays":[],"ending":{"type":"never"},"rrule":"FREQ=HOURLY"}),
    ] {
        let before = f.snapshot();
        assert_eq!(
            post(&f, &s, &a, &create("bad", "bad", standard(), r)).status,
            400
        );
        assert!(f.snapshot() == before);
    }
    for n in 0..28 {
        let id = format!("limit-{n}");
        assert_eq!(
            post(
                &f,
                &s,
                &a,
                &create(
                    &id,
                    &id,
                    data("2026-01-01", "2026-01-02"),
                    rule("daily", 1, json!({"type":"never"}))
                )
            )
            .status,
            200
        );
    }
    let over = query(&f, &s, &a, "2026-01-01", "2027-01-01", "UTC");
    assert_eq!(over.status, 400);
    assert_eq!(over.body["error"], "recurrence_query_limit");
    assert!(over.body.get("events").is_none());
    assert_eq!(
        query(&f, &s, &a, "2026-10-25", "2026-10-26", "UTC").body["events"]
            .as_array()
            .unwrap()
            .len(),
        28
    );
    // Only this resource-bound fixture adds rows without business history.
    let c = f.connection();
    let encoded: String = c
        .query_row("SELECT data FROM calendar_series LIMIT 1", [], |r| r.get(0))
        .unwrap();
    for n in 28..1001 {
        c.execute(
            "INSERT INTO calendar_series VALUES(?1,1,0,?2)",
            (format!("limit-{n}"), &encoded),
        )
        .unwrap();
    }
    let over = query(&f, &s, &a, "2026-10-25", "2026-10-26", "UTC");
    assert_eq!(over.status, 400);
    assert_eq!(over.body["error"], "recurrence_query_limit");
    s.stop();
}
