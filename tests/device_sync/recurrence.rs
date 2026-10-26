//! Recurrence acceptance uses real processes, HTTP and independent SQL only.
use super::{
    backup_restore::{artifact_bytes, assert_no_pending, backup_command, backup_ok, read_snapshot},
    todos::Terminal,
    *,
};
fn data(start: &str, end: &str) -> Value {
    json!({"title":"recurrence fixture","description":null,"location":null,"time":{"type":"all_day","start_date":start,"end_date":end}})
}
fn rule(frequency: &str, interval: u32, ending: Value) -> Value {
    json!({"frequency":frequency,"interval":interval,"weekdays":[],"ending":ending})
}
fn standard() -> Value {
    data("2026-10-25", "2026-10-26")
}
fn daily() -> Value {
    rule("daily", 1, json!({"type":"count","count":5}))
}
fn create(key: &str, id: &str, event: Value, rule: Value) -> Value {
    json!({"request_id":key,"id":id,"base_version":0,"data":event,"rule":rule})
}
fn replace(key: &str, version: i64, event: Value, rule: Value) -> Value {
    json!({"request_id":key,"base_version":version,"data":event,"rule":rule})
}
fn instance(key: &str, version: i64, event: Value) -> Value {
    json!({"request_id":key,"base_version":version,"data":event})
}
fn remove(key: &str, version: i64) -> Value {
    json!({"request_id":key,"base_version":version})
}
fn call(
    f: &Fixture,
    s: &Server,
    h: &Path,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Response {
    request(f, &s.address, Some(h), method, path, body)
}
fn post(f: &Fixture, s: &Server, h: &Path, body: &Value) -> Response {
    call(f, s, h, "POST", "/event-series", Some(body))
}
fn query(f: &Fixture, s: &Server, h: &Path, start: &str, end: &str, zone: &str) -> Response {
    call(
        f,
        s,
        h,
        "GET",
        &format!("/events?start_date={start}&end_date={end}&time_zone={zone}"),
        None,
    )
}
fn positions(r: &Response) -> Vec<u64> {
    r.body["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["position"].as_u64().unwrap())
        .collect()
}
#[test]
fn recurrence_instances_moves_cancellations_metadata_and_delete_are_complete_two_terminal_state() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    let original = create("shared", "shared", standard(), daily());
    let created = post(&f, &s, &a, &original);
    assert_eq!(created.status, 200);
    let initial = query(&f, &s, &a, "2026-10-25", "2026-10-30", "UTC");
    assert_eq!(positions(&initial), [0, 1, 2, 3, 4]);
    let mut expected = initial.body.clone();
    expected["time_zone"] = json!("Pacific/Auckland");
    assert!(query(&f, &s, &a, "2026-10-25", "2026-10-30", "Pacific/Auckland").body == expected);
    let stable = initial.body["events"][1]["id"].clone();
    let moved = instance("move", 1, data("2027-01-01", "2027-01-04"));
    assert_eq!(
        call(
            &f,
            &s,
            &b,
            "PUT",
            "/event-series/shared/instances/1",
            Some(&moved)
        )
        .status,
        200
    );
    assert_eq!(
        positions(&query(&f, &s, &a, "2026-10-25", "2026-10-30", "UTC")),
        [0, 2, 3, 4]
    );
    let entered = query(&f, &s, &a, "2027-01-02", "2027-01-03", "UTC");
    assert_eq!(positions(&entered), [1]);
    assert!(entered.body["events"][0]["id"] == stable);
    assert_eq!(entered.body["events"][0]["nominal_date"], "2026-10-26");
    assert_eq!(
        query(&f, &s, &a, "2027-01-04", "2027-01-05", "UTC").body["events"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/event-series/shared/instances/2",
            Some(&remove("cancel", 2))
        )
        .status,
        200
    );
    assert_eq!(
        positions(&query(&f, &s, &a, "2026-10-25", "2026-11-01", "UTC")),
        [0, 3, 4]
    );
    assert_eq!(
        call(&f, &s, &a, "GET", "/event-series/shared/instances/2", None).status,
        404
    );
    let locked = replace(
        "locked",
        3,
        standard(),
        rule("weekly", 1, json!({"type":"never"})),
    );
    let mut locked = locked;
    locked["rule"]["weekdays"] = json!([7]);
    let rejected = call(&f, &s, &a, "PUT", "/event-series/shared", Some(&locked));
    assert_eq!(rejected.status, 409);
    assert_eq!(rejected.body["error"], "series_schedule_locked");
    let mut metadata = standard();
    metadata["title"] = json!("series title changed");
    let updated = call(
        &f,
        &s,
        &a,
        "PUT",
        "/event-series/shared",
        Some(&replace("metadata", 3, metadata, daily())),
    );
    assert_eq!(updated.status, 200);
    assert_eq!(
        updated.body["series"]["data"]["exceptions"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(call(&f, &s, &a, "PUT", "/event-series/shared", Some(&locked)).body == rejected.body);
    let out = instance("move-out", 4, data("2028-02-01", "2028-02-02"));
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/event-series/shared/instances/1",
            Some(&out)
        )
        .status,
        200
    );
    assert_eq!(
        query(&f, &s, &a, "2027-01-01", "2027-01-05", "UTC").body["events"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        positions(&query(&f, &s, &a, "2028-02-01", "2028-02-02", "UTC")),
        [1]
    );
    let mut ca = Terminal::new(&f, &s, a.clone());
    let mut cb = Terminal::new(&f, &s, b.clone());
    ca.sync(&f, &s);
    cb.sync(&f, &s);
    assert!(ca.state == cb.state);
    assert_eq!(
        ca.item("series", "shared")["data"]["exceptions"][0]["position"],
        1
    );
    let before = f.snapshot();
    assert!(post(&f, &s, &a, &original).body == created.body);
    assert!(f.snapshot() == before);
    let gone = call(
        &f,
        &s,
        &b,
        "DELETE",
        "/event-series/shared",
        Some(&remove("delete", 5)),
    );
    assert_eq!(gone.status, 200);
    assert_eq!(gone.body["series"]["deleted"], true);
    ca.sync(&f, &s);
    cb.sync(&f, &s);
    assert!(ca.state == cb.state);
    assert_eq!(ca.item("series", "shared")["deleted"], true);
    for (start, end) in [
        ("2026-10-25", "2026-10-30"),
        ("2028-02-01", "2028-02-03"),
        ("9998-01-01", "9998-01-02"),
    ] {
        assert!(
            query(&f, &s, &a, start, end, "UTC").body["events"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }
    assert_eq!(
        post(&f, &s, &a, &create("revive", "shared", standard(), daily())).body["error"],
        "series_deleted"
    );
    // Same raw ID and request key in every authority namespace must remain distinct.
    assert_eq!(
        push(&f, &s, &a, &put("shared", "shared", 0, "legacy fixture")).status,
        200
    );
    assert_eq!(call(&f,&s,&a,"POST","/todos",Some(&json!({"request_id":"shared","id":"shared","base_version":0,"title":"todo fixture"}))).status,200);
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/events",
            Some(&json!({"request_id":"shared","id":"shared","base_version":0,"data":standard()}))
        )
        .status,
        200
    );
    ca.sync(&f, &s);
    cb.sync(&f, &s);
    assert!(ca.state == cb.state);
    assert_eq!(ca.item("series", "shared")["deleted"], true);
    for kind in ["record", "todo", "event"] {
        assert_eq!(ca.item(kind, "shared")["deleted"], false);
    }
    let backup = f.directory.path().join("all");
    backup_ok(&f, "create", &f.db, Some(&backup));
    backup_ok(&f, "check", &backup, None);
    s.stop();
    f.assert_no_credentials_in_logs(&s.log, &[&a, &b]);
}
#[test]
fn recurrence_http_calendar_arithmetic_dst_overlap_and_nanosecond_order() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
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
    s.stop();
}
#[test]
fn recurrence_concurrent_retries_versions_and_sql_receipt_failure_roll_back_the_aggregate() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    let body = create("one", "one", standard(), daily());
    let statuses = thread::scope(|scope| {
        let handles: Vec<_> = (0..4)
            .map(|_| scope.spawn(|| post(&f, &s, &a, &body).status))
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(statuses, [200; 4]);
    assert_eq!(f.count("SELECT count(*) FROM sync_changes"), 1);
    let first = instance("race-a", 1, data("2027-01-01", "2027-01-02"));
    let second = remove("race-b", 1);
    let (r1, r2) = thread::scope(|scope| {
        let a = scope.spawn(|| {
            call(
                &f,
                &s,
                &a,
                "PUT",
                "/event-series/one/instances/1",
                Some(&first),
            )
        });
        let b = scope.spawn(|| call(&f, &s, &b, "DELETE", "/event-series/one", Some(&second)));
        (a.join().unwrap(), b.join().unwrap())
    });
    assert!([r1.status, r2.status] == [200, 409] || [r1.status, r2.status] == [409, 200]);
    assert!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/event-series/one/instances/1",
            Some(&first)
        )
        .body
            == r1.body
    );
    assert!(call(&f, &s, &b, "DELETE", "/event-series/one", Some(&second)).body == r2.body);
    assert_eq!(
        post(&f, &s, &a, &create("two", "two", standard(), daily())).status,
        200
    );
    f.connection().execute_batch("CREATE TRIGGER fail_series BEFORE INSERT ON series_requests BEGIN SELECT RAISE(ABORT,'isolated fixture'); END;").unwrap();
    for (method, path, body) in [
        (
            "POST",
            "/event-series",
            create("fail-create", "three", standard(), daily()),
        ),
        (
            "PUT",
            "/event-series/two/instances/0",
            instance("fail-move", 1, data("2027-01-01", "2027-01-03")),
        ),
        (
            "DELETE",
            "/event-series/two/instances/1",
            remove("fail-cancel", 1),
        ),
        (
            "PUT",
            "/event-series/two",
            replace("fail-group", 1, standard(), daily()),
        ),
        ("DELETE", "/event-series/two", remove("fail-delete", 1)),
    ] {
        let before = f.snapshot();
        assert_eq!(call(&f, &s, &a, method, path, Some(&body)).status, 500);
        assert!(f.snapshot() == before);
    }
    f.connection()
        .execute_batch("DROP TRIGGER fail_series")
        .unwrap();
    let retry = instance("fail-move", 1, data("2027-01-01", "2027-01-03"));
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/event-series/two/instances/0",
            Some(&retry)
        )
        .status,
        200
    );
    let before = f.snapshot();
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/event-series/two/instances/0",
            Some(&retry)
        )
        .status,
        200
    );
    assert!(f.snapshot() == before);
    let generation = f.generation();
    let old_pid = s.pid;
    s.stop();
    let mut next = Server::start(&f);
    assert_ne!(old_pid, next.pid);
    assert_eq!(generation, f.generation());
    assert!(f.snapshot() == before);
    assert_eq!(
        call(
            &f,
            &next,
            &a,
            "PUT",
            "/event-series/one/instances/1",
            Some(&first)
        )
        .status,
        r1.status
    );
    assert_eq!(
        call(&f, &next, &b, "DELETE", "/event-series/one", Some(&second)).status,
        r2.status
    );
    assert_eq!(
        positions(&query(&f, &next, &a, "2027-01-01", "2027-01-03", "UTC"))
            .iter()
            .filter(|p| **p == 0)
            .count(),
        1
    );
    next.stop();
}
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
            Some("7"),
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
#[path = "recurrence_recovery.rs"]
mod recovery;

#[test]
fn recurrence_rule_edits_keep_slot_ids_and_timed_moved_intervals_use_exact_overlap() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    assert_eq!(
        post(&f, &s, &a, &create("edit", "edit", standard(), daily())).status,
        200
    );
    let before = call(&f, &s, &a, "GET", "/event-series/edit/instances/1", None);
    let r = rule("monthly", 2, json!({"type":"until","date":"2027-12-25"}));
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/event-series/edit",
            Some(&replace(
                "rule-edit",
                1,
                data("2026-12-25", "2026-12-26"),
                r
            ))
        )
        .status,
        200
    );
    let after = call(&f, &s, &a, "GET", "/event-series/edit/instances/1", None);
    assert!(after.body["instance"]["id"] == before.body["instance"]["id"]);
    assert_eq!(after.body["instance"]["nominal_date"], "2027-02-25");
    let moved = json!({"title":"precise moved","time":{"type":"timed","start_at":"2026-12-31T23:59:59.999999999Z","end_at":"2027-01-02T00:00:00.000000000Z","time_zone":"UTC"}});
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/event-series/edit/instances/1",
            Some(&instance("move-exact", 2, moved))
        )
        .status,
        200
    );
    let inside = query(&f, &s, &a, "2027-01-01", "2027-01-02", "UTC");
    assert_eq!(positions(&inside), [1]);
    assert!(inside.body["events"][0]["id"] == before.body["instance"]["id"]);
    assert!(
        query(&f, &s, &a, "2027-01-02", "2027-01-03", "UTC").body["events"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        query(&f, &s, &a, "2027-02-25", "2027-02-26", "UTC").body["events"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let original = query(&f, &s, &a, "2026-12-31", "2027-01-01", "UTC");
    assert_eq!(positions(&original), [1]);
    let again = query(&f, &s, &a, "2026-12-31", "2027-01-01", "UTC");
    assert!(again.body == original.body);
    s.stop();
}

#[test]
fn recurrence_exclusive_max_date_boundary_does_not_project_unneeded_future_ends() {
    for (event, frequency, start, end, position) in [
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
    ] {
        let f = Fixture::new();
        let a = f.add("A");
        let mut s = Server::start(&f);
        assert_eq!(
            post(
                &f,
                &s,
                &a,
                &create(
                    "edge",
                    "edge",
                    event,
                    rule(frequency, 1, json!({"type":"never"}))
                )
            )
            .status,
            200
        );
        let result = query(&f, &s, &a, start, end, "UTC");
        assert_eq!(result.status, 200);
        assert_eq!(positions(&result), [position]);
        s.stop();
    }
}
