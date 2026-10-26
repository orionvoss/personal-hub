//! Calendar acceptance uses only private fixtures, real HTTP and independent SQL.
use super::backup_restore::{
    artifact_bytes, assert_no_pending, backup_command, backup_ok, read_snapshot,
};
use super::todos::Terminal;
use super::*;
fn timed(start: &str, end: &str, zone: &str) -> Value {
    json!({"type":"timed","start_at":start,"end_at":end,"time_zone":zone})
}
fn all_day(start: &str, end: &str) -> Value {
    json!({"type":"all_day","start_date":start,"end_date":end})
}
fn data(time: Value) -> Value {
    json!({"title":"模拟日历 🦀","description":"非敏感夹具\nsecond line","location":"测试地点","time":time})
}
fn standard() -> Value {
    data(timed(
        "2026-10-24T23:30:00+08:00",
        "2026-10-25T01:30:00+08:00",
        "Asia/Hong_Kong",
    ))
}
fn create(key: &str, id: &str, data: Value) -> Value {
    json!({"request_id":key,"id":id,"base_version":0,"data":data})
}
fn replace(key: &str, version: i64, data: Value) -> Value {
    json!({"request_id":key,"base_version":version,"data":data})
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
    call(f, s, h, "POST", "/events", Some(body))
}
fn edit(f: &Fixture, s: &Server, h: &Path, id: &str, body: &Value) -> Response {
    call(f, s, h, "PUT", &format!("/events/{id}"), Some(body))
}
fn drop_event(f: &Fixture, s: &Server, h: &Path, id: &str, body: &Value) -> Response {
    call(f, s, h, "DELETE", &format!("/events/{id}"), Some(body))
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
fn ids(r: &Response) -> Vec<&str> {
    r.body["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap())
        .collect()
}
#[test]
fn calendar_two_terminals_crud_moves_conversions_conflicts_and_three_type_isolation() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    assert_eq!(f.count("SELECT count(*) FROM events"), 0);
    let mut ca = Terminal::new(&f, &s, a.clone());
    let mut cb = Terminal::new(&f, &s, b.clone());
    let original = create("shared", "shared", standard());
    let made = post(&f, &s, &a, &original);
    assert_eq!(made.status, 200);
    assert_eq!(made.body["event"]["version"], 1);
    assert!(made.body["event"]["data"]["time"]["start_at"] == "2026-10-24T15:30:00.000000000Z");
    let mut equivalent = original.clone();
    equivalent["data"]["time"]["start_at"] = json!("2026-10-24T15:30:00Z");
    equivalent["data"]["time"]["end_at"] = json!("2026-10-24T17:30:00Z");
    assert!(post(&f, &s, &a, &equivalent).body == made.body);
    cb.sync(&f, &s);
    assert!(cb.item("event", "shared") == &made.body["event"]);
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/todos",
            Some(&json!({"request_id":"shared","id":"shared","base_version":0,"title":"模拟待办"}))
        )
        .status,
        200
    );
    assert_eq!(
        push(&f, &s, &a, &put("shared", "shared", 0, "legacy fixture")).status,
        200
    );
    let moved = data(timed(
        "2026-10-26T10:00:00Z",
        "2026-10-26T11:00:00Z",
        "Europe/London",
    ));
    assert_eq!(
        edit(&f, &s, &b, "shared", &replace("move", 1, moved)).status,
        200
    );
    ca.sync(&f, &s);
    assert_eq!(ca.item("event", "shared")["version"], 2);
    assert_eq!(
        query(&f, &s, &a, "2026-10-24", "2026-10-26", "Asia/Hong_Kong").body["events"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    let all = data(all_day("2026-12-31", "2027-01-03"));
    let transition = replace("to-all-day", 2, all.clone());
    let changed = edit(&f, &s, &a, "shared", &transition);
    assert_eq!(changed.status, 200);
    assert!(
        changed.body["event"]["data"]["time"]
            .get("start_at")
            .is_none()
    );
    let same = edit(
        &f,
        &s,
        &a,
        "shared",
        &replace("same-state-new-key", 3, all.clone()),
    );
    assert_eq!(same.status, 200);
    assert_eq!(same.body["event"]["version"], 4);
    let conflict_body = replace("stale", 2, all);
    let conflict = edit(&f, &s, &b, "shared", &conflict_body);
    assert_eq!(conflict.status, 409);
    assert_eq!(conflict.body["error"], "version_conflict");
    let before = f.snapshot();
    assert!(post(&f, &s, &a, &original).body == made.body);
    assert!(edit(&f, &s, &a, "shared", &transition).body == changed.body);
    assert!(f.snapshot() == before);
    assert_eq!(
        edit(&f, &s, &a, "shared", &replace("shared", 4, standard())).body["error"],
        "idempotency_key_reused"
    );
    assert_eq!(
        post(&f, &s, &b, &create("shared", "other", standard())).status,
        200
    );
    let gone = drop_event(&f, &s, &b, "shared", &remove("delete", 4));
    assert_eq!(gone.status, 200);
    assert_eq!(gone.body["event"]["deleted"], true);
    assert!(gone.body["event"]["data"].is_null());
    ca.sync(&f, &s);
    cb.sync(&f, &s);
    assert!(ca.state == cb.state);
    assert_eq!(ca.item("event", "shared")["version"], 5);
    assert_eq!(ca.item("todo", "shared")["version"], 1);
    assert_eq!(ca.item("record", "shared")["version"], 1);
    assert_eq!(call(&f, &s, &a, "GET", "/events/shared", None).status, 404);
    for (method, path, body) in [
        ("POST", "/events", create("recreate", "shared", standard())),
        ("PUT", "/events/shared", replace("old", 1, standard())),
        ("PUT", "/events/shared", replace("latest", 5, standard())),
        ("DELETE", "/events/shared", remove("again", 5)),
    ] {
        assert_eq!(
            call(&f, &s, &a, method, path, Some(&body)).body["error"],
            "event_deleted"
        );
    }
    assert!(edit(&f, &s, &b, "shared", &conflict_body).body == conflict.body);
    assert_eq!(
        push(
            &f,
            &s,
            &a,
            &put("legacy-modify", "shared", 1, "test carrier")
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
            "/todos/shared/title",
            Some(&json!({"request_id":"todo-modify","base_version":1,"title":"独立待办"}))
        )
        .status,
        200
    );
    assert_eq!(f.count("SELECT version FROM events WHERE id='shared'"), 5);
    assert_eq!(call(&f, &s, &a, "GET", "/events/other", None).status, 200);
    let backup = f.directory.path().join("mixed");
    backup_ok(&f, "create", &f.db, Some(&backup));
    backup_ok(&f, "check", &backup, None);
    s.stop();
    f.assert_no_credentials_in_logs(&s.log, &[&a, &b]);
    let log = fs::read_to_string(&s.log).unwrap();
    assert!(!log.contains("模拟日历") && !log.contains("测试地点"));
}
#[test]
fn calendar_range_overlap_half_open_order_timezone_year_leap_and_nanosecond_boundaries() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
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
    s.stop();
}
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
            Some("7"),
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
#[test]
fn calendar_concurrent_retries_versions_and_real_mid_sql_failure_roll_back_every_table() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    let request = create("retry", "one", standard());
    let (l, r) = thread::scope(|scope| {
        let l = scope.spawn(|| post(&f, &s, &a, &request));
        let r = scope.spawn(|| post(&f, &s, &a, &request));
        (l.join().unwrap(), r.join().unwrap())
    });
    assert_eq!(l.status, 200);
    assert_eq!(r.status, 200);
    assert!(l.body == r.body);
    assert_eq!(f.count("SELECT count(*) FROM event_requests"), 1);
    let left = replace("race-a", 1, data(all_day("2026-10-24", "2026-10-25")));
    let right = replace("race-b", 1, standard());
    let (l, r) = thread::scope(|scope| {
        let l = scope.spawn(|| edit(&f, &s, &a, "one", &left));
        let r = scope.spawn(|| edit(&f, &s, &b, "one", &right));
        (l.join().unwrap(), r.join().unwrap())
    });
    assert!((l.status == 200 && r.status == 409) || (l.status == 409 && r.status == 200));
    assert_eq!(f.count("SELECT version FROM events WHERE id='one'"), 2);
    let snapshot = f.snapshot();
    assert!(edit(&f, &s, &a, "one", &left).body == l.body);
    assert!(edit(&f, &s, &b, "one", &right).body == r.body);
    assert!(f.snapshot() == snapshot);
    for id in ["edit", "delete"] {
        assert_eq!(post(&f, &s, &a, &create(id, id, standard())).status, 200);
    }
    f.connection().execute_batch("CREATE TRIGGER fail_event_receipt BEFORE INSERT ON event_requests WHEN NEW.request_id LIKE 'fail-%' BEGIN SELECT RAISE(ABORT,'acceptance rollback'); END;").unwrap();
    let before = f.snapshot();
    let requests = [
        ("POST", "/events", create("fail-create", "new", standard())),
        (
            "PUT",
            "/events/edit",
            replace("fail-edit", 1, data(all_day("2026-10-24", "2026-10-27"))),
        ),
        ("DELETE", "/events/delete", remove("fail-delete", 1)),
    ];
    for (method, path, body) in &requests {
        assert_eq!(call(&f, &s, &a, method, path, Some(body)).status, 500);
        assert!(
            f.snapshot() == before,
            "independent disk rows, versions, logs, receipts or sequence changed"
        );
    }
    f.connection()
        .execute_batch("DROP TRIGGER fail_event_receipt")
        .unwrap();
    for (method, path, body) in &requests {
        let response = call(&f, &s, &a, method, path, Some(body));
        assert_eq!(response.status, 200);
        let before = f.snapshot();
        assert!(call(&f, &s, &a, method, path, Some(body)).body == response.body);
        assert!(f.snapshot() == before);
    }
    s.stop();
    println!(
        "PASS calendar atomicity: concurrent retry/version races; real SQL failure after state/log writes; all tables and sequence rolled back; original keys safely retried"
    );
}
#[test]
fn calendar_actual_new_pid_retains_generation_deletes_success_conflict_revocation_and_ack() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let c = f.add("C");
    let mut s = Server::start(&f);
    let initial = create("first", "one", standard());
    let created = post(&f, &s, &c, &initial);
    assert_eq!(created.status, 200);
    let changed = edit(
        &f,
        &s,
        &a,
        "one",
        &replace("move", 1, data(all_day("2026-10-24", "2026-10-27"))),
    );
    assert_eq!(changed.status, 200);
    let stale = replace("stale", 1, standard());
    let conflict = edit(&f, &s, &b, "one", &stale);
    assert_eq!(conflict.status, 409);
    let deletion = remove("delete", 2);
    let gone = drop_event(&f, &s, &a, "one", &deletion);
    assert_eq!(gone.status, 200);
    assert_eq!(
        post(&f, &s, &a, &create("other", "other", standard())).status,
        200
    );
    assert!(f.admin(&["device", "revoke", "C"]).status.success());
    let mut ca = Terminal::new(&f, &s, a.clone());
    ca.sync(&f, &s);
    let before = f.snapshot();
    let generation = f.generation();
    let pid = s.pid;
    s.stop();
    let mut next = Server::start(&f);
    assert_ne!(pid, next.pid);
    assert!(f.snapshot() == before && f.generation() == generation);
    assert_eq!(post(&f, &next, &c, &initial).status, 401);
    assert!(edit(&f, &next, &b, "one", &stale).body == conflict.body);
    assert!(drop_event(&f, &next, &a, "one", &deletion).body == gone.body);
    assert_eq!(call(&f, &next, &a, "GET", "/events/one", None).status, 404);
    assert_eq!(
        call(&f, &next, &a, "GET", "/events/other", None).status,
        200
    );
    assert_eq!(
        call(&f, &next, &a, "GET", "/devices/me", None).body["acknowledged_cursor"],
        4
    );
    assert_eq!(
        post(&f, &next, &a, &create("revive", "one", standard())).body["error"],
        "event_deleted"
    );
    let mut cb = Terminal::new(&f, &next, b.clone());
    cb.sync(&f, &next);
    assert!(ca.state == cb.state);
    next.stop();
    f.assert_no_credentials_in_logs(&next.log, &[&a, &b, &c]);
    println!(
        "PASS calendar restart: real PID {pid} -> {}; generation, deleted state, cache, revocation and confirmation retained",
        next.pid
    );
}
#[path = "event_recovery.rs"]
mod recovery;

#[test]
fn calendar_local_page_assets_use_same_service_and_do_not_embed_device_credentials() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    for (path, mime, marker) in [
        ("/calendar", "text/html", "calendar-grid"),
        ("/assets/calendar.css", "text/css", ".month-grid"),
        (
            "/assets/calendar.js",
            "text/javascript",
            "/calendar/resolve-time",
        ),
    ] {
        let headers = NamedTempFile::new_in(f.directory.path()).unwrap();
        let body = NamedTempFile::new_in(f.directory.path()).unwrap();
        let output = Command::new("curl")
            .args([
                "--noproxy",
                "*",
                "--silent",
                "--show-error",
                "--max-time",
                "6",
                "--dump-header",
            ])
            .arg(headers.path())
            .arg("--output")
            .arg(body.path())
            .arg("--write-out")
            .arg("%{http_code}")
            .arg(format!("http://{}{path}", s.address))
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"200");
        let meta = fs::read_to_string(headers.path())
            .unwrap()
            .to_ascii_lowercase();
        assert!(
            meta.contains(mime)
                && meta.contains("cache-control: no-store")
                && meta.contains("x-content-type-options: nosniff")
        );
        assert!(
            meta.contains("content-security-policy:")
                && meta.contains("connect-src 'self'")
                && meta.contains("frame-ancestors 'none'")
        );
        let text = fs::read_to_string(body.path()).unwrap();
        assert!(text.contains(marker));
        let credential = fs::read_to_string(&a).unwrap();
        assert!(!text.contains(credential.trim()));
        assert!(
            !text.contains("https://") && !text.contains("http://"),
            "runtime resources must stay local"
        );
    }
    s.stop();
}
