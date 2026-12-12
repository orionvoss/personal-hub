//! Calendar acceptance uses only private fixtures, real HTTP and independent SQL.
use super::*;
use crate::support::calendar_range as query;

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

fn post(f: &Fixture, s: &Server, h: &Path, body: &Value) -> Response {
    call(f, s, h, "POST", "/events", Some(body))
}

fn edit(f: &Fixture, s: &Server, h: &Path, id: &str, body: &Value) -> Response {
    call(f, s, h, "PUT", &format!("/events/{id}"), Some(body))
}

fn drop_event(f: &Fixture, s: &Server, h: &Path, id: &str, body: &Value) -> Response {
    call(f, s, h, "DELETE", &format!("/events/{id}"), Some(body))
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
fn milestones_share_event_creation_and_include_only_their_calendar_day() {
    let f = Fixture::new();
    let a = f.add("A");
    let s = Server::start(&f);
    let local = json!({"type":"date","date":"2026-10-25"});
    let instant =
        json!({"type":"instant","at":"2026-10-25T00:00:00+08:00","time_zone":"Asia/Hong_Kong"});
    for (id, time) in [("day", local), ("clock", instant)] {
        let body = create(id, id, data(time.clone()));
        let saved = post(&f, &s, &a, &body);
        assert_eq!(saved.status, 200);
        assert_eq!(post(&f, &s, &a, &body).body, saved.body);
        let series_id = format!("repeat-{id}");
        let series = super::recurrence::create(
            &series_id,
            &series_id,
            data(time),
            super::recurrence::daily(),
        );
        assert_eq!(
            call(&f, &s, &a, "POST", "/event-series", Some(&series)).status,
            200
        );
    }
    let day = |from, until, zone| query(&f, &s, &a, from, until, zone);
    assert!(ids(&day("2026-10-24", "2026-10-25", "Asia/Hong_Kong")).is_empty());
    assert_eq!(
        ids(&day("2026-10-25", "2026-10-26", "Asia/Hong_Kong")),
        ["day", "s:repeat-day:0", "clock", "s:repeat-clock:0"]
    );
    assert_eq!(
        ids(&day("2026-10-24", "2026-10-25", "UTC")),
        ["clock", "s:repeat-clock:0"]
    );
    let following = day("2026-10-26", "2026-10-27", "Asia/Hong_Kong");
    assert_eq!(ids(&following), ["s:repeat-day:1", "s:repeat-clock:1"]);
    assert_eq!(
        following.body["events"][0]["data"]["time"],
        json!({"type":"date","date":"2026-10-26"})
    );
    assert_eq!(
        following.body["events"][1]["data"]["time"]["at"],
        "2026-10-25T16:00:00.000000000Z"
    );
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
    let revoked = f.add("C");
    assert_eq!(
        post(
            &f,
            &s,
            &revoked,
            &create("revoked-seed", "revoked", standard())
        )
        .status,
        200
    );
    assert!(f.admin(&["device", "revoke", "C"]).status.success());

    let retry_req = create("conc-retry", "conc-retry", standard());
    let (l, r) = thread::scope(|scope| {
        let l = scope.spawn(|| post(&f, &s, &a, &retry_req));
        let r = scope.spawn(|| post(&f, &s, &a, &retry_req));
        (l.join().unwrap(), r.join().unwrap())
    });
    assert_eq!(l.status, 200);
    assert_eq!(r.status, 200);
    assert!(l.body == r.body);
    let left = replace("conc-race-a", 1, data(all_day("2026-10-24", "2026-10-25")));
    let right = replace("conc-race-b", 1, standard());
    let (l, r) = thread::scope(|scope| {
        let l = scope.spawn(|| edit(&f, &s, &a, "conc-retry", &left));
        let r = scope.spawn(|| edit(&f, &s, &b, "conc-retry", &right));
        (l.join().unwrap(), r.join().unwrap())
    });
    assert!((l.status == 200 && r.status == 409) || (l.status == 409 && r.status == 200));
    assert_eq!(
        f.count("SELECT version FROM events WHERE id='conc-retry'"),
        2
    );
    let conc_snap = f.snapshot();
    assert!(edit(&f, &s, &a, "conc-retry", &left).body == l.body);
    assert!(edit(&f, &s, &b, "conc-retry", &right).body == r.body);
    assert!(f.snapshot() == conc_snap);
    for id in ["conc-edit", "conc-delete"] {
        assert_eq!(post(&f, &s, &a, &create(id, id, standard())).status, 200);
    }
    f.connection().execute_batch("CREATE TRIGGER fail_event_receipt BEFORE INSERT ON event_requests WHEN NEW.request_id LIKE 'conc-fail-%' BEGIN SELECT RAISE(ABORT,'acceptance rollback'); END;").unwrap();
    let before = f.snapshot();
    let requests = [
        (
            "POST",
            "/events",
            create("conc-fail-create", "conc-new", standard()),
        ),
        (
            "PUT",
            "/events/conc-edit",
            replace(
                "conc-fail-edit",
                1,
                data(all_day("2026-10-24", "2026-10-27")),
            ),
        ),
        (
            "DELETE",
            "/events/conc-delete",
            remove("conc-fail-delete", 1),
        ),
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
        let snap = f.snapshot();
        assert!(call(&f, &s, &a, method, path, Some(body)).body == response.body);
        assert!(f.snapshot() == snap);
    }

    ca.sync(&f, &s);
    let state_before_restart = f.snapshot();
    let gen_before_restart = f.generation();
    let old_pid = s.pid;
    s.stop();
    let mut next = Server::start(&f);
    assert_ne!(old_pid, next.pid);
    assert!(f.snapshot() == state_before_restart && f.generation() == gen_before_restart);
    assert_eq!(
        call(&f, &next, &revoked, "GET", "/events/other", None).status,
        401
    );
    assert!(edit(&f, &next, &b, "shared", &conflict_body).body == conflict.body);
    assert!(drop_event(&f, &next, &b, "shared", &remove("delete", 4)).body == gone.body);
    assert_eq!(
        call(&f, &next, &a, "GET", "/events/shared", None).status,
        404
    );
    assert_eq!(
        call(&f, &next, &a, "GET", "/devices/me", None).body["acknowledged_cursor"],
        ca.cursor
    );
    next.stop();
    f.assert_no_credentials_in_logs(&next.log, &[&a, &b, &revoked]);
    let log = fs::read_to_string(&next.log).unwrap();
    assert!(!log.contains("模拟日历") && !log.contains("测试地点"));
}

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
    let mixed = " A中🦀\n ";
    exact["description"] = json!(format!("{mixed}{}", "x".repeat(8192 - mixed.len())));
    exact["location"] = json!(format!("{mixed}{}", "a".repeat(1024 - mixed.len())));
    let initial = create("exact", "exact", exact.clone());
    assert_eq!(post(&f, &s, &a, &initial).status, 200);
    let saved = call(&f, &s, &a, "GET", "/events/exact", None).body;
    for field in ["title", "description", "location"] {
        assert!(
            saved["event"]["data"][field] == exact[field],
            "{field} changed"
        );
    }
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

#[test]
fn calendar_backup_restore_wal_and_corruption_rejection() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut original = Server::start(&f);
    let initial = create("shared", "shared", standard());
    assert_eq!(post(&f, &original, &a, &initial).status, 200);
    assert_eq!(
        post(&f, &original, &a, &create("gone", "gone", standard())).status,
        200
    );
    assert_eq!(
        drop_event(&f, &original, &b, "gone", &remove("delete", 1)).status,
        200
    );
    assert_eq!(
        push(
            &f,
            &original,
            &a,
            &put("shared", "shared", 0, "legacy fixture")
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &f,
            &original,
            &a,
            "POST",
            "/todos",
            Some(&json!({"request_id":"shared","id":"shared","base_version":0,"title":"模拟待办"}))
        )
        .status,
        200
    );
    let wal = f.connection();
    wal.pragma_update(None, "journal_mode", "WAL").unwrap();
    wal.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    wal.execute_batch("BEGIN; SELECT count(*) FROM events")
        .unwrap();
    let moved = edit(
        &f,
        &original,
        &b,
        "shared",
        &replace("move", 1, data(all_day("2026-12-31", "2027-01-03"))),
    );
    assert_eq!(moved.status, 200);
    let conflict = replace("old-conflict", 1, standard());
    assert_eq!(edit(&f, &original, &a, "shared", &conflict).status, 409);
    let mut before_a = Terminal::new(&f, &original, a.clone());
    before_a.sync(&f, &original);
    let artifact = f.directory.path().join("calendar-backup");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    wal.execute_batch("ROLLBACK").unwrap();
    let bytes = artifact_bytes(&artifact);
    let old = f.generation();
    assert_eq!(
        post(&f, &original, &a, &create("outside", "outside", standard())).status,
        200
    );
    let restored = restore_fixture(&artifact, "restore");
    assert_ne!(old, restored.generation());
    assert_eq!(
        restored.count("SELECT count(*) FROM events WHERE id='outside'"),
        0
    );
    assert_eq!(
        restored.count("SELECT baseline_sequence FROM sync_history"),
        6
    );
    let mut s = Server::start(&restored);
    assert_eq!(post(&restored, &s, &a, &initial).status, 401);
    let ra = restored.add("new-A");
    let rb = restored.add("new-B");
    assert_eq!(
        request_text_generation(
            &restored,
            &s.address,
            Some(&ra),
            "GET",
            "/events/shared",
            None,
            Some(&old)
        )
        .body["error"],
        "sync_generation_mismatch"
    );
    assert_eq!(
        post(&restored, &s, &ra, &create("early", "early", standard())).body["error"],
        "baseline_required"
    );
    let mut ca = Terminal::new(&restored, &s, ra.clone());
    let mut cb = Terminal::new(&restored, &s, rb.clone());
    ca.sync(&restored, &s);
    cb.sync(&restored, &s);
    assert!(ca.state == before_a.state && ca.state == cb.state);
    assert_eq!(ca.item("event", "gone")["deleted"], true);
    let new = create("fresh", "fresh", standard());
    let success = post(&restored, &s, &ra, &new);
    assert_eq!(success.status, 200);
    s.stop();
    let mut next = Server::start(&restored);
    assert!(post(&restored, &next, &ra, &new).body == success.body);
    next.stop();
    original.stop();

    assert_corruptions_rejected(
        &f,
        &artifact,
        &[
            ("missing-table", "DROP TABLE event_requests"),
            ("missing-index", "DROP INDEX events_timed_range"),
            (
                "current",
                "UPDATE events SET data=json_set(data,'$.title','changed') WHERE id='shared'",
            ),
            (
                "history",
                "UPDATE sync_changes SET event_data=json_set(event_data,'$.location','changed') WHERE event_id='shared' AND version=1",
            ),
            (
                "empty-interval",
                "UPDATE events SET data=json_set(data,'$.time.end_date','2026-12-31') WHERE id='shared'; UPDATE sync_changes SET event_data=json_set(event_data,'$.time.end_date','2026-12-31') WHERE event_id='shared' AND version=2",
            ),
            (
                "resurrection",
                "UPDATE events SET deleted=0,data=(SELECT event_data FROM sync_changes WHERE event_id='gone' AND version=1) WHERE id='gone'",
            ),
            (
                "wrong-request",
                "UPDATE event_requests SET request_json=json_set(request_json,'$.base_version',3) WHERE request_id='move'",
            ),
            (
                "wrong-conflict",
                "UPDATE event_requests SET response_json=json_set(response_json,'$.current.version',1) WHERE request_id='old-conflict'",
            ),
            ("future", "PRAGMA user_version=99"),
        ],
    );
    assert!(artifact_bytes(&artifact) == bytes);
    assert_no_pending(&f);
    assert_no_pending(&restored);
}
