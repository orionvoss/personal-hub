use super::*;

#[test]
fn recurrence_dates_boundaries_gates_and_limits() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    assert_http_gates(
        &f,
        &s,
        &a,
        &[
            ("POST", "/event-series", Some("bad")),
            ("GET", "/event-series/%FF", None),
            ("PUT", "/event-series/one/instances/bad", Some("bad")),
        ],
    );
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

    let cases = [
        (
            "monthly",
            data("2024-01-31", "2024-02-01"),
            rule("monthly", 1, json!({"type":"count","count":4})),
            vec!["2024-01-31", "2024-02-29", "2024-03-31", "2024-04-30"],
        ),
        (
            "yearly",
            data("2024-02-29", "2024-03-01"),
            rule("yearly", 2, json!({"type":"until","date":"2028-02-29"})),
            vec!["2024-02-29", "2026-02-28", "2028-02-29"],
        ),
        (
            "daily",
            data("2024-02-27", "2024-02-28"),
            rule("daily", 2, json!({"type":"count","count":3})),
            vec!["2024-02-27", "2024-02-29", "2024-03-02"],
        ),
        (
            "weekly",
            data("2024-01-31", "2024-02-02"),
            json!({"frequency":"weekly","interval":2,"weekdays":[1,3,5],"ending":{"type":"count","count":4}}),
            vec!["2024-01-31", "2024-02-02", "2024-02-12", "2024-02-14"],
        ),
    ];
    for (id, event, r, dates) in cases {
        assert_eq!(post(&f, &s, &a, &create(id, id, event, r)).status, 200);
        for (position, date) in dates.iter().enumerate() {
            let r = call(
                &f,
                &s,
                &a,
                "GET",
                &format!("/event-series/{id}/instances/{position}"),
                None,
            );
            assert_eq!(r.status, 200);
            assert_eq!(r.body["instance"]["data"]["time"]["start_date"], *date);
        }
        assert_eq!(
            call(
                &f,
                &s,
                &a,
                "GET",
                &format!("/event-series/{id}/instances/{}", dates.len()),
                None
            )
            .status,
            404
        );
    }
    let timed = json!({"title":"DST","time":{"type":"timed","start_at":"2026-03-07T02:30:00.000000001-05:00","end_at":"2026-03-07T03:30:00.000000001-05:00","time_zone":"America/New_York"}});
    assert_eq!(
        post(&f, &s, &a, &create("dst", "dst", timed, daily())).status,
        200
    );
    let range = query(&f, &s, &a, "2026-03-07", "2026-03-11", "America/New_York");
    assert_eq!(positions(&range), [0, 2, 3]);
    assert_eq!(
        range.body["events"][1]["data"]["time"]["start_at"],
        "2026-03-09T06:30:00.000000001Z"
    );
    let daily9 = json!({"title":"local-nine","time":{"type":"timed","start_at":"2026-03-07T09:00:00-05:00","end_at":"2026-03-07T10:00:00-05:00","time_zone":"America/New_York"}});
    assert_eq!(
        post(&f, &s, &a, &create("nine", "nine", daily9, daily())).status,
        200
    );
    let one = call(&f, &s, &a, "GET", "/event-series/nine/instances/1", None);
    assert_eq!(
        one.body["instance"]["data"]["time"]["start_at"],
        "2026-03-08T13:00:00.000000000Z"
    );
    let utc = query(&f, &s, &a, "2026-03-08", "2026-03-09", "UTC");
    assert_eq!(utc.status, 200);
    assert!(
        utc.body["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["series_id"] == "nine")
    );
    // Long-running infinite series can be queried near year 9999 without a DTSTART scan.
    assert_eq!(
        post(
            &f,
            &s,
            &a,
            &create(
                "early",
                "early",
                data("0001-01-01", "0001-01-03"),
                rule("daily", 1, json!({"type":"never"}))
            )
        )
        .status,
        200
    );
    let far = query(&f, &s, &a, "9998-12-30", "9998-12-31", "UTC");
    assert_eq!(far.status, 200);
    assert_eq!(far.body["events"].as_array().unwrap().len(), 2);
    assert!(far.body["events"][0]["position"].as_u64().unwrap() > 3_000_000);
    for id in ["dst", "nine", "early"] {
        assert_eq!(
            call(
                &f,
                &s,
                &a,
                "DELETE",
                &format!("/event-series/{id}"),
                Some(&remove(&format!("clean-{id}"), 1))
            )
            .status,
            200
        );
    }

    for (idx, (event, frequency, start, end, position)) in [
        (
            data("9998-01-01", "9999-01-01"),
            "yearly",
            "9998-12-30",
            "9998-12-31",
            0,
        ),
        (
            data("9999-12-29", "9999-12-30"),
            "daily",
            "9999-12-30",
            "9999-12-31",
            1,
        ),
        (
            json!({"title":"edge","time":{"type":"timed","start_at":"9999-12-29T00:00:00Z","end_at":"9999-12-30T00:00:00Z","time_zone":"UTC"}}),
            "daily",
            "9999-12-30",
            "9999-12-31",
            1,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let id = format!("edge-{idx}");
        assert_eq!(
            post(
                &f,
                &s,
                &a,
                &create(
                    &id,
                    &id,
                    event,
                    rule(frequency, 1, json!({"type":"never"}))
                )
            )
            .status,
            200
        );
        let result = query(&f, &s, &a, start, end, "UTC");
        assert_eq!(result.status, 200);
        assert!(
            positions(&result).contains(&position),
            "missing position {position} for {id}"
        );
        assert_eq!(
            call(
                &f,
                &s,
                &a,
                "DELETE",
                &format!("/event-series/{id}"),
                Some(&remove(&format!("del-{idx}"), 1))
            )
            .status,
            200
        );
    }

    assert_eq!(
        post(
            &f,
            &s,
            &a,
            &create(
                "limit-0",
                "limit-0",
                data("2026-01-01", "2026-01-02"),
                rule("daily", 1, json!({"type":"never"}))
            )
        )
        .status,
        200
    );
    let c = f.connection();
    let encoded: String = c
        .query_row(
            "SELECT data FROM calendar_series WHERE id='limit-0'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    c.execute(
        "WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<27)
        INSERT INTO calendar_series(id,version,deleted,data) SELECT printf('limit-%d',x),1,0,?1 FROM n",
        [&encoded],
    )
    .unwrap();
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
    c.execute(
        "WITH RECURSIVE n(x) AS (VALUES(28) UNION ALL SELECT x+1 FROM n WHERE x<1000)
        INSERT INTO calendar_series(id,version,deleted,data) SELECT printf('limit-%d',x),1,0,?1 FROM n",
        [&encoded],
    )
    .unwrap();
    let over = query(&f, &s, &a, "2026-10-25", "2026-10-26", "UTC");
    assert_eq!(over.status, 400);
    assert_eq!(over.body["error"], "recurrence_query_limit");
    s.stop();
}
