//! Calendar completion: real processes, strict queries and atomic series restoration.
use super::backup_restore::{artifact_bytes, backup_command, backup_ok, read_snapshot};
use super::todos::{Terminal, rehash_artifact};
use super::*;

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
fn data(title: &str, date: &str) -> Value {
    json!({"title":title,"description":null,"location":null,
        "time":{"type":"all_day","start_date":date,"end_date":format!("{}-{:02}",&date[..7],date[8..].parse::<u32>().unwrap()+1)}})
}
fn rule(count: u32) -> Value {
    json!({"frequency":"daily","interval":1,"weekdays":[],"ending":{"type":"count","count":count}})
}
fn series(f: &Fixture, s: &Server, h: &Path, id: &str, count: u32) -> Response {
    call(
        f,
        s,
        h,
        "POST",
        "/event-series",
        Some(&json!({"request_id":id,"id":id,"base_version":0,
        "data":data("Default Needle","2026-10-25"),"rule":rule(count)})),
    )
}
fn op(key: &str, version: i64) -> Value {
    json!({"request_id":key,"base_version":version})
}
fn restore(f: &Fixture, s: &Server, h: &Path, id: &str, pos: u32, body: &Value) -> Response {
    call(
        f,
        s,
        h,
        "POST",
        &format!("/event-series/{id}/instances/{pos}/restore"),
        Some(body),
    )
}
fn query(f: &Fixture, s: &Server, h: &Path, extra: &str) -> Response {
    call(
        f,
        s,
        h,
        "GET",
        &format!("/events?start_date=2026-10-25&end_date=2026-10-30&time_zone=UTC{extra}"),
        None,
    )
}
fn encode(text: &str) -> String {
    text.bytes().map(|b| format!("%{b:02X}")).collect()
}
fn ids(body: &Value, key: &str) -> Vec<String> {
    body[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap().to_owned())
        .collect()
}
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
#[test]
fn calendar_search_filters_before_limits_and_disabled_categories_skip_expansion() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    let c = f.connection();
    c.execute("WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<10002)
        INSERT INTO events SELECT printf('e-%05d',x),1,0,json_set(?1,'$.title',CASE WHEN x=10002 THEN 'last needle' ELSE 'other' END) FROM n",
        [data("other","2026-10-26").to_string()]).unwrap();
    assert_eq!(query(&f, &s, &a, "").status, 400);
    let r = query(&f, &s, &a, "&q=needle");
    assert_eq!(r.status, 200);
    assert_eq!(ids(&r.body, "events"), ["e-10002"]);
    c.execute("WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<10002)
        INSERT INTO todos(id,version,deleted,title,completed,deadline,plan) SELECT printf('t-%05d',x),1,0,
        CASE WHEN x=10002 THEN 'last needle' ELSE 'other' END,0,?1,?2 FROM n",
        (json!({"type":"date","date":"2026-10-26"}).to_string(),
        json!({"start_at":"2026-10-26T01:00:00.000000000Z","end_at":"2026-10-26T02:00:00.000000000Z","time_zone":"UTC"}).to_string())).unwrap();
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
        INSERT INTO calendar_series SELECT printf('s-%04d',x),1,0,?1 FROM n",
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
#[test]
fn calendar_filtered_total_limit_and_recurrence_work_budget_fail_whole_query() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    let c = f.connection();
    c.execute("WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<5001)
        INSERT INTO todos(id,version,deleted,title,completed,deadline,plan) SELECT printf('t-%05d',x),1,0,'needle',0,?1,?2 FROM n",
        (json!({"type":"date","date":"2026-10-26"}).to_string(),
        json!({"start_at":"2026-10-26T01:00:00.000000000Z","end_at":"2026-10-26T02:00:00.000000000Z","time_zone":"UTC"}).to_string())).unwrap();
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
        INSERT INTO calendar_series SELECT printf('s-%04d',x),1,0,?1 FROM n",
        [
            json!({"event":data("none","2026-01-01"),"rule":rule(1000),"exceptions":[]})
                .to_string(),
        ],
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
    s.stop();
}
#[test]
fn calendar_series_discovery_seek_pages_summaries_and_nominal_exception_positions() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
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
                &json!({"request_id":"move","base_version":1,"data":data("far away","2028-01-01")})
            )
        )
        .status,
        200
    );
    assert_eq!(call(&f,&s,&a,"PUT","/event-series/c-outside",Some(&json!({"request_id":"group","base_version":1,"data":data("future","2030-01-01"),"rule":rule(1)}))).status,200);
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
    s.stop();
}
#[test]
fn calendar_restore_edit_move_cancel_identity_lock_replay_and_permanent_delete() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    assert_eq!(series(&f, &s, &a, "one", 4).status, 200);
    let cancel = op("cancel", 1);
    let cancel_result = call(
        &f,
        &s,
        &a,
        "DELETE",
        "/event-series/one/instances/0",
        Some(&cancel),
    );
    assert_eq!(cancel_result.status, 200);
    for (pos, version, date) in [(1, 2, "2026-10-26"), (2, 3, "2027-01-01")] {
        assert_eq!(call(&f,&s,&a,"PUT",&format!("/event-series/one/instances/{pos}"),Some(&json!({"request_id":format!("edit-{pos}"),"base_version":version,"data":data("changed",date)}))).status,200);
    }
    for (version, pos) in (4..).zip([0, 1, 2]) {
        let request = op(&format!("restore-{pos}"), version);
        let restored = restore(&f, &s, &a, "one", pos, &request);
        assert_eq!(restored.status, 200);
        let before = f.snapshot();
        assert!(restore(&f, &s, &a, "one", pos, &request).body == restored.body);
        assert!(before == f.snapshot());
        let instance = call(
            &f,
            &s,
            &b,
            "GET",
            &format!("/event-series/one/instances/{pos}"),
            None,
        );
        assert_eq!(instance.body["instance"]["id"], format!("s:one:{pos}"));
        assert_eq!(instance.body["instance"]["exception"], false);
        assert_eq!(
            restored.body["series"]["data"]["exceptions"]
                .as_array()
                .unwrap()
                .len(),
            2 - pos as usize
        );
        let duplicate = restore(
            &f,
            &s,
            &a,
            "one",
            pos,
            &op(&format!("duplicate-{pos}"), version + 1),
        );
        assert_eq!(duplicate.body["error"], "exception_not_found");
        assert!(
            restore(
                &f,
                &s,
                &a,
                "one",
                pos,
                &op(&format!("duplicate-{pos}"), version + 1)
            )
            .body
                == duplicate.body
        );
        if pos == 0 {
            let locked = call(
                &f,
                &s,
                &a,
                "PUT",
                "/event-series/one",
                Some(
                    &json!({"request_id":"locked","base_version":5,"data":data("defaults","2026-11-01"),"rule":rule(4)}),
                ),
            );
            assert_eq!(locked.body["error"], "series_schedule_locked");
        }
    }
    assert!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/event-series/one/instances/0",
            Some(&cancel)
        )
        .body
            == cancel_result.body
    );
    assert_eq!(
        restore(&f, &s, &a, "one", 0, &cancel).body["error"],
        "idempotency_key_reused"
    );
    let mut ta = Terminal::new(&f, &s, a.clone());
    let mut tb = Terminal::new(&f, &s, b.clone());
    ta.sync(&f, &s);
    tb.sync(&f, &s);
    assert!(ta.item("series", "one") == tb.item("series", "one"));
    assert!(
        ta.item("series", "one")["data"]["exceptions"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(call(&f,&s,&a,"PUT","/event-series/one",Some(&json!({"request_id":"unlocked","base_version":7,"data":data("defaults","2026-11-01"),"rule":rule(4)}))).status,200);
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/event-series/one",
            Some(&op("gone", 8))
        )
        .status,
        200
    );
    assert_eq!(
        restore(&f, &s, &b, "one", 0, &op("cannot-revive", 9)).body["error"],
        "series_deleted"
    );
    assert!(restore(&f, &s, &a, "one", 0, &op("restore-0", 4)).body["series"]["data"].is_object());
    s.stop();
}
#[test]
fn calendar_restore_real_sql_failure_concurrency_and_new_process_exact_receipts() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    assert_eq!(series(&f, &s, &a, "one", 3).status, 200);
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/event-series/one/instances/1",
            Some(&op("cancel", 1))
        )
        .status,
        200
    );
    let request = op("restore", 2);
    f.connection().execute_batch("CREATE TRIGGER fail_restore BEFORE INSERT ON series_requests BEGIN SELECT RAISE(ABORT,'fixture'); END").unwrap();
    let before = f.snapshot();
    assert_eq!(restore(&f, &s, &a, "one", 1, &request).status, 500);
    assert!(before == f.snapshot());
    f.connection()
        .execute_batch("DROP TRIGGER fail_restore")
        .unwrap();
    let results = thread::scope(|scope| {
        let jobs: Vec<_> = (0..4)
            .map(|_| scope.spawn(|| restore(&f, &s, &a, "one", 1, &request)))
            .collect();
        jobs.into_iter()
            .map(|j| j.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert!(
        results
            .iter()
            .all(|r| r.status == 200 && r.body == results[0].body)
    );
    assert_eq!(f.count("SELECT count(*) FROM sync_changes"), 3);
    let stale = op("stale", 2);
    let conflict = restore(&f, &s, &b, "one", 1, &stale);
    assert_eq!(conflict.body["error"], "version_conflict");
    let generation = f.generation();
    let snapshot = f.snapshot();
    let pid = s.pid;
    s.stop();
    let mut next = Server::start(&f);
    assert_ne!(pid, next.pid);
    assert_eq!(f.generation(), generation);
    assert!(restore(&f, &next, &a, "one", 1, &request).body == results[0].body);
    assert!(restore(&f, &next, &b, "one", 1, &stale).body == conflict.body);
    assert!(snapshot == f.snapshot());
    next.stop();
}
#[test]
fn calendar_restore_races_whole_edit_and_delete_share_one_version() {
    for delete in [false, true] {
        let f = Fixture::new();
        let a = f.add("A");
        let b = f.add("B");
        let mut s = Server::start(&f);
        series(&f, &s, &a, "race", 2);
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/event-series/race/instances/0",
            Some(&op("cancel", 1)),
        );
        let restore_request = op("restore", 2);
        let whole = if delete {
            op("whole", 2)
        } else {
            json!({"request_id":"whole","base_version":2,"data":data("new defaults","2026-10-25"),"rule":rule(2)})
        };
        let (one, two) = thread::scope(|scope| {
            let x = scope.spawn(|| restore(&f, &s, &a, "race", 0, &restore_request));
            let y = scope.spawn(|| {
                call(
                    &f,
                    &s,
                    &b,
                    if delete { "DELETE" } else { "PUT" },
                    "/event-series/race",
                    Some(&whole),
                )
            });
            (x.join().unwrap(), y.join().unwrap())
        });
        assert!([one.status, two.status] == [200, 409] || [one.status, two.status] == [409, 200]);
        assert_eq!(f.count("SELECT version FROM calendar_series"), 3);
        assert_eq!(f.count("SELECT count(*) FROM sync_changes"), 3);
        assert!(restore(&f, &s, &a, "race", 0, &restore_request).body == one.body);
        assert!(
            call(
                &f,
                &s,
                &b,
                if delete { "DELETE" } else { "PUT" },
                "/event-series/race",
                Some(&whole)
            )
            .body
                == two.body
        );
        s.stop();
    }
}
#[test]
fn calendar_schema_nine_readonly_upgrade_preserves_old_receipts_and_rejects_new_operation() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    series(&f, &s, &a, "one", 2);
    let cancel = op("old-cancel", 1);
    let success = call(
        &f,
        &s,
        &a,
        "DELETE",
        "/event-series/one/instances/0",
        Some(&cancel),
    );
    let stale = op("old-stale", 1);
    let conflict = call(
        &f,
        &s,
        &a,
        "DELETE",
        "/event-series/one/instances/1",
        Some(&stale),
    );
    s.stop();
    f.connection()
        .pragma_update(None, "user_version", 9)
        .unwrap();
    let artifact = f.directory.path().join("schema-nine");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    let bytes = artifact_bytes(&artifact);
    backup_ok(&f, "check", &artifact, None);
    let mut restored = Fixture::new();
    let dest = restored.directory.path().join("restored");
    backup_ok(&restored, "restore", &artifact, Some(&dest));
    restored.db = dest.join("database.sqlite3");
    assert_eq!(restored.count("PRAGMA user_version"), 10);
    assert!(artifact_bytes(&artifact) == bytes);
    let mut next = Server::start(&f);
    assert_eq!(f.count("PRAGMA user_version"), 10);
    assert!(
        call(
            &f,
            &next,
            &a,
            "DELETE",
            "/event-series/one/instances/0",
            Some(&cancel)
        )
        .body
            == success.body
    );
    assert!(
        call(
            &f,
            &next,
            &a,
            "DELETE",
            "/event-series/one/instances/1",
            Some(&stale)
        )
        .body
            == conflict.body
    );
    assert_eq!(
        restore(&f, &next, &a, "one", 0, &op("new-restore", 2)).status,
        200
    );
    next.stop();
    let current = f.directory.path().join("current");
    backup_ok(&f, "create", &f.db, Some(&current));
    let c = Connection::open(current.join("database.sqlite3")).unwrap();
    c.pragma_update(None, "user_version", 9).unwrap();
    c.close().unwrap();
    rehash_artifact(&current);
    let manifest = current.join("manifest.json");
    let mut m: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    m["schema_version"] = json!(9);
    fs::write(&manifest, m.to_string()).unwrap();
    assert!(
        !backup_command(&f, "check", &current, None)
            .output()
            .unwrap()
            .status
            .success()
    );
}
#[test]
fn calendar_restore_wal_backup_recovery_full_baselines_and_strict_damage_rejection() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    series(&f, &s, &a, "one", 3);
    series(&f, &s, &a, "gone", 2);
    call(
        &f,
        &s,
        &a,
        "DELETE",
        "/event-series/one/instances/0",
        Some(&op("cancel", 1)),
    );
    call(
        &f,
        &s,
        &a,
        "PUT",
        "/event-series/one/instances/1",
        Some(&json!({"request_id":"move","base_version":2,"data":data("moved","2027-01-01")})),
    );
    call(
        &f,
        &s,
        &a,
        "DELETE",
        "/event-series/gone",
        Some(&op("delete", 1)),
    );
    call(
        &f,
        &s,
        &a,
        "POST",
        "/todos",
        Some(
            &json!({"request_id":"todo","id":"todo","base_version":0,"title":"planned","deadline":{"type":"date","date":"2026-10-26"},
        "plan":{"start_at":"2026-10-26T01:00:00.123456789Z","end_at":"2026-10-26T02:00:00.987654321Z","time_zone":"UTC"}}),
        ),
    );
    call(
        &f,
        &s,
        &a,
        "POST",
        "/events",
        Some(
            &json!({"request_id":"event","id":"event","base_version":0,"data":data("single","2026-10-26")}),
        ),
    );
    push(&f, &s, &a, &put("record", "record", 0, "fixture"));
    let wal = f.connection();
    wal.pragma_update(None, "journal_mode", "WAL").unwrap();
    wal.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    wal.execute_batch("BEGIN; SELECT count(*) FROM calendar_series")
        .unwrap();
    let request = op("wal-restore", 3);
    let success = restore(&f, &s, &a, "one", 0, &request);
    assert_eq!(success.status, 200);
    let conflict = restore(&f, &s, &b, "one", 1, &op("stale", 3));
    assert_eq!(conflict.status, 409);
    let raw = f.directory.path().join("raw.sqlite3");
    fs::copy(&f.db, &raw).unwrap();
    assert_eq!(
        read_snapshot(&raw)
            .query_row(
                "SELECT version FROM calendar_series WHERE id='one'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        3
    );
    let artifact = f.directory.path().join("wal");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    assert_eq!(
        read_snapshot(&artifact.join("database.sqlite3"))
            .query_row(
                "SELECT version FROM calendar_series WHERE id='one'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        4
    );
    wal.execute_batch("ROLLBACK").unwrap();
    let mut r = Fixture::new();
    let dest = r.directory.path().join("restored");
    backup_ok(&r, "restore", &artifact, Some(&dest));
    r.db = dest.join("database.sqlite3");
    assert_ne!(f.generation(), r.generation());
    let ra = r.add("new-A");
    let rb = r.add("new-B");
    let mut rs = Server::start(&r);
    assert_eq!(restore(&r, &rs, &a, "one", 1, &op("old", 4)).status, 401);
    assert_eq!(
        restore(&r, &rs, &ra, "one", 1, &op("early", 4)).body["error"],
        "baseline_required"
    );
    for h in [&ra, &rb] {
        let mut t = Terminal::new(&r, &rs, h.clone());
        t.sync(&r, &rs);
        assert!(t.item("series", "one") == &success.body["series"]);
        assert_eq!(t.item("series", "gone")["deleted"], true);
        assert_eq!(
            t.item("todo", "todo")["plan"]["start_at"],
            "2026-10-26T01:00:00.123456789Z"
        );
        assert_eq!(t.item("event", "event")["version"], 1);
        assert_eq!(t.item("record", "record")["version"], 1);
    }
    let after = op("after", 4);
    let result = restore(&r, &rs, &ra, "one", 1, &after);
    assert_eq!(result.status, 200);
    let old_generation = r.generation();
    let old_pid = rs.pid;
    rs.stop();
    let mut new = Server::start(&r);
    assert_ne!(new.pid, old_pid);
    assert_eq!(r.generation(), old_generation);
    assert!(restore(&r, &new, &ra, "one", 1, &after).body == result.body);
    let fresh = r.directory.path().join("fresh");
    backup_ok(&r, "create", &r.db, Some(&fresh));
    backup_ok(&r, "check", &fresh, None);
    for damage in [
        "UPDATE series_requests SET request_json=json_set(request_json,'$.operation.position',2) WHERE request_id='wal-restore'",
        "UPDATE series_requests SET response_json=json_set(response_json,'$.series.version',99) WHERE request_id='wal-restore'",
        "UPDATE calendar_series SET data=json_set(data,'$.exceptions',json('[]')) WHERE id='one'",
    ] {
        let bad = f.directory.path().join(format!("damage-{}", damage.len()));
        fs::create_dir(&bad).unwrap();
        for name in ["database.sqlite3", "manifest.json"] {
            fs::copy(artifact.join(name), bad.join(name)).unwrap();
        }
        let c = Connection::open(bad.join("database.sqlite3")).unwrap();
        c.execute_batch(damage).unwrap();
        c.close().unwrap();
        rehash_artifact(&bad);
        assert!(
            !backup_command(&f, "check", &bad, None)
                .output()
                .unwrap()
                .status
                .success()
        );
    }
    new.stop();
    s.stop();
}
