//! Deadline acceptance: normal processes, HTTP, independent SQL and strict backups.
use super::*;
use crate::support::calendar_range as query;
use std::io::{BufRead, BufReader, Read};
use std::net::TcpStream;

fn date(day: &str) -> Value {
    json!({"type":"date","date":day})
}

fn point(at: &str) -> Value {
    json!({"type":"instant","at":at,"time_zone":"Asia/Hong_Kong"})
}

fn create(key: &str, id: &str, deadline: Value) -> Value {
    json!({"request_id":key,"id":id,"base_version":0,"title":"deadline fixture","deadline":deadline})
}

fn change(key: &str, version: i64, deadline: Value) -> Value {
    json!({"request_id":key,"base_version":version,"deadline":deadline})
}

fn todo_ids(r: &Response) -> Vec<String> {
    r.body["todos"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap().to_owned())
        .collect()
}

fn set(f: &Fixture, s: &Server, h: &Path, id: &str, body: &Value) -> Response {
    call(f, s, h, "PUT", &format!("/todos/{id}/deadline"), Some(body))
}

fn open_keepalive_streams(f: &Fixture, s: &Server, a: &Path) -> Vec<TcpStream> {
    let generation = f.generation();
    let credential = fs::read_to_string(a).unwrap();
    let mut streams = Vec::new();
    for _ in 0..8 {
        let mut stream = TcpStream::connect(&s.address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        write!(
            stream,
            "GET /todos?due=all&time_zone=UTC HTTP/1.1\r\nHost: {}\r\n{}\r\nX-Personal-Hub-Generation: {}\r\nX-Personal-Hub-Sync-Protocol: {SYNC_PROTOCOL}\r\nConnection: keep-alive\r\n\r\n",
            s.address,
            credential.trim_end(),
            generation
        )
        .unwrap();
        let mut response = BufReader::new(&mut stream);
        let mut line = String::new();
        response.read_line(&mut line).unwrap();
        assert!(line.starts_with("HTTP/1.1 200"));
        let mut length = None;
        loop {
            line.clear();
            response.read_line(&mut line).unwrap();
            if line == "\r\n" {
                break;
            }
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = Some(value.trim().parse::<usize>().unwrap());
            }
        }
        let mut body = vec![0; length.unwrap()];
        response.read_exact(&mut body).unwrap();
        assert!(serde_json::from_slice::<Value>(&body).unwrap()["todos"].is_array());
        streams.push(stream);
    }
    streams
}

#[test]
fn deadlines_lifecycle_concurrency_sql_rollback_and_keepalive_drain() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    let first = call(
        &f,
        &s,
        &a,
        "POST",
        "/todos",
        Some(&create("create", "one", date("2026-10-26"))),
    );
    assert_eq!(first.status, 200);
    assert_eq!(first.body["sequence"], 1);
    let mut tb = Terminal::new(&f, &s, b.clone());
    tb.sync(&f, &s);
    assert!(tb.item("todo", "one") == &first.body["todo"]);
    let r = query(&f, &s, &a, "2026-10-26", "2026-10-27", "UTC");
    assert_eq!(todo_ids(&r), ["one"]);
    assert!(r.body["todos"][0] == first.body["todo"]);
    assert_eq!(f.count("SELECT count(*) FROM events"), 0);
    assert_eq!(f.count("SELECT count(*) FROM calendar_series"), 0);
    let moved = set(&f, &s, &a, "one", &change("move", 1, date("2026-10-27")));
    assert_eq!(moved.status, 200);
    assert!(todo_ids(&query(&f, &s, &a, "2026-10-26", "2026-10-27", "UTC")).is_empty());
    assert_eq!(
        todo_ids(&query(
            &f,
            &s,
            &a,
            "2026-10-27",
            "2026-10-28",
            "America/New_York"
        )),
        ["one"]
    );
    let exact = point("2026-10-27T00:00:00.123456789+08:00");
    let r = set(&f, &s, &a, "one", &change("instant", 2, exact));
    assert_eq!(r.status, 200);
    assert_eq!(
        r.body["todo"]["deadline"]["at"],
        "2026-10-26T16:00:00.123456789Z"
    );
    assert_eq!(
        todo_ids(&query(&f, &s, &a, "2026-10-26", "2026-10-27", "UTC")),
        ["one"]
    );
    assert!(todo_ids(&query(&f, &s, &a, "2026-10-27", "2026-10-28", "UTC")).is_empty());
    let details = json!({"request_id":"details","base_version":3,"title":"updated","completed":true,"deadline":r.body["todo"]["deadline"]});
    let r = call(&f, &s, &a, "PUT", "/todos/one", Some(&details));
    assert_eq!(r.status, 200);
    assert_eq!(r.body["todo"]["completed"], true);
    let r = call(
        &f,
        &s,
        &a,
        "PUT",
        "/todos/one/completion",
        Some(&json!({"request_id":"undo","base_version":4,"completed":false})),
    );
    assert_eq!(r.status, 200);
    assert!(r.body["todo"]["deadline"].is_object());
    let r = call(
        &f,
        &s,
        &a,
        "PUT",
        "/todos/one/title",
        Some(&json!({"request_id":"title","base_version":5,"title":"renamed"})),
    );
    assert_eq!(r.status, 200);
    assert!(r.body["todo"]["deadline"].is_object());
    assert_eq!(
        set(
            &f,
            &s,
            &a,
            "one",
            &change("date-again", 6, date("2026-10-28"))
        )
        .status,
        200
    );
    let clear = change("clear", 7, Value::Null);
    let r = set(&f, &s, &a, "one", &clear);
    assert_eq!(r.status, 200);
    assert!(r.body["todo"].get("deadline").is_none());
    assert!(todo_ids(&query(&f, &s, &a, "2026-10-01", "2026-11-01", "UTC")).is_empty());
    assert_eq!(
        todo_ids(&call(
            &f,
            &s,
            &a,
            "GET",
            "/todos?due=none&time_zone=UTC",
            None
        )),
        ["one"]
    );
    let deleted = call(
        &f,
        &s,
        &a,
        "DELETE",
        "/todos/one",
        Some(&json!({"request_id":"delete","base_version":8})),
    );
    assert_eq!(deleted.status, 200);
    assert!(todo_ids(&call(&f, &s, &a, "GET", "/todos", None)).is_empty());
    assert_eq!(call(&f, &s, &a, "GET", "/todos/one", None).status, 404);
    assert_eq!(
        set(&f, &s, &a, "one", &change("revive", 9, date("2026-10-30"))).body["error"],
        "todo_deleted"
    );
    assert!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/todos",
            Some(&create("create", "one", date("2026-10-26")))
        )
        .body
            == first.body
    );
    tb.sync(&f, &s);
    assert!(tb.item("todo", "one") == &deleted.body["todo"]);
    assert_eq!(f.count("SELECT count(*) FROM todos"), 1);

    for (i, (method, path, op)) in [
        ("PUT", "title", json!({"title":"racing"})),
        ("PUT", "completion", json!({"completed":true})),
        ("DELETE", "", json!({})),
    ]
    .into_iter()
    .enumerate()
    {
        let id = format!("race-{i}");
        assert_eq!(
            call(
                &f,
                &s,
                &a,
                "POST",
                "/todos",
                Some(&create(&id, &id, date("2026-10-26")))
            )
            .status,
            200
        );
        let d = change(&format!("deadline-{i}"), 1, date("2026-10-27"));
        let mut op = op;
        op["request_id"] = json!(format!("other-{i}"));
        op["base_version"] = json!(1);
        let path = if path.is_empty() {
            format!("/todos/{id}")
        } else {
            format!("/todos/{id}/{path}")
        };
        let (one, two) = thread::scope(|scope| {
            let one = scope.spawn(|| set(&f, &s, &a, &id, &d));
            let two = scope.spawn(|| call(&f, &s, &b, method, &path, Some(&op)));
            (one.join().unwrap(), two.join().unwrap())
        });
        let mut statuses = [one.status, two.status];
        statuses.sort();
        assert_eq!(statuses, [200, 409]);
        assert_eq!(
            f.count(&format!("SELECT version FROM todos WHERE id='{id}'")),
            2
        );
        assert!(set(&f, &s, &a, &id, &d).body == one.body);
    }
    let original = create("retry", "retry", date("2026-10-26"));
    let results = thread::scope(|scope| {
        let one = scope.spawn(|| call(&f, &s, &a, "POST", "/todos", Some(&original)));
        let two = scope.spawn(|| call(&f, &s, &a, "POST", "/todos", Some(&original)));
        (one.join().unwrap(), two.join().unwrap())
    });
    assert_eq!(results.0.status, 200);
    assert!(results.0.body == results.1.body);
    let mut version = 1;
    for (method, path, body) in [
        (
            "POST",
            "/todos/new".to_owned(),
            create("fail-create", "new", date("2026-10-26")),
        ),
        (
            "PUT",
            "/todos/retry/deadline".to_owned(),
            change("fail-set", 1, point("2026-10-26T12:00:00.123456789Z")),
        ),
        (
            "PUT",
            "/todos/retry".to_owned(),
            json!({"request_id":"fail-details","base_version":2,"title":"full","completed":true,"deadline":date("2026-10-28")}),
        ),
        (
            "PUT",
            "/todos/retry/deadline".to_owned(),
            change("fail-clear", 3, Value::Null),
        ),
        (
            "DELETE",
            "/todos/retry".to_owned(),
            json!({"request_id":"fail-delete","base_version":4}),
        ),
    ] {
        let path = if method == "POST" { "/todos" } else { &path };
        let before = f.snapshot();
        f.connection().execute_batch("CREATE TRIGGER deadline_fixture_failure BEFORE INSERT ON todo_requests BEGIN SELECT RAISE(ABORT,'isolated fixture'); END").unwrap();
        assert_eq!(call(&f, &s, &a, method, path, Some(&body)).status, 500);
        assert!(f.snapshot() == before);
        f.connection()
            .execute_batch("DROP TRIGGER deadline_fixture_failure")
            .unwrap();
        assert_eq!(call(&f, &s, &a, method, path, Some(&body)).status, 200);
        if method != "POST" {
            version += 1;
        }
    }
    assert_eq!(version, 5);
    let before = f.snapshot();
    let genid = f.generation();
    let pid = s.pid;
    let streams = open_keepalive_streams(&f, &s, &a);
    s.stop();
    drop(streams);
    assert_eq!(f.generation(), genid);

    let mut next = Server::start(&f);
    assert_ne!(next.pid, pid);
    assert_eq!(f.generation(), genid);
    assert!(f.snapshot() == before);
    assert!(call(&f, &next, &a, "POST", "/todos", Some(&original)).body == results.0.body);
    let artifact = f.directory.path().join("all-transitions");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    let streams = open_keepalive_streams(&f, &next, &a);
    next.stop();
    drop(streams);
    assert_eq!(f.generation(), genid);
    assert_no_pending(&f);
}

#[test]
fn deadlines_inputs_gates_filters_ranges_and_limits() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    let before = f.snapshot();
    for d in [
        json!({"type":"date","date":"2026-02-30"}),
        json!({"type":"date","date":"2026-10-26","time_zone":"UTC"}),
        json!({"type":"instant","at":"2026-10-26T10:00:00","time_zone":"UTC"}),
        json!({"type":"instant","at":"2026-10-26T10:00:60Z","time_zone":"UTC"}),
        json!({"type":"instant","at":"2026-10-26T10:00:00.1234567890Z","time_zone":"UTC"}),
        json!({"type":"instant","at":"2026-10-26T10:00:00Z","time_zone":"bad"}),
        json!({"type":"timed","at":"2026-10-26T10:00:00Z","time_zone":"UTC"}),
    ] {
        assert_eq!(
            call(
                &f,
                &s,
                &a,
                "POST",
                "/todos",
                Some(&create("invalid", "bad", d))
            )
            .status,
            400
        );
        assert!(f.snapshot() == before);
    }
    let original = create("same", "one", point("2026-10-26T10:00:00.123456789+08:00"));
    let first = call(&f, &s, &a, "POST", "/todos", Some(&original));
    assert_eq!(first.status, 200);
    let normalized = create("same", "one", point("2026-10-26T02:00:00.123456789Z"));
    assert!(call(&f, &s, &a, "POST", "/todos", Some(&normalized)).body == first.body);
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/todos",
            Some(&create("same", "one", Value::Null))
        )
        .body["error"],
        "idempotency_key_reused"
    );
    for (path, body) in [
        (
            "/todos/one/deadline",
            json!({"request_id":"missing","base_version":1}),
        ),
        (
            "/todos/one",
            json!({"request_id":"missing","base_version":1,"title":"x","completed":false}),
        ),
        (
            "/todos/one",
            json!({"request_id":"missing","base_version":1,"title":"x","deadline":null}),
        ),
    ] {
        assert_eq!(call(&f, &s, &a, "PUT", path, Some(&body)).status, 400);
    }
    let duplicate = r#"{"request_id":"dupe","base_version":1,"deadline":{"type":"date","date":"2026-10-26","date":"2026-10-27"}}"#;
    assert_eq!(
        request_text(
            &f,
            &s.address,
            Some(&a),
            "PUT",
            "/todos/one/deadline",
            Some(duplicate)
        )
        .status,
        400
    );
    assert_http_gates(
        &f,
        &s,
        &a,
        &[
            ("GET", "/todos", None),
            ("GET", "/todos/one", None),
            ("PUT", "/todos/one/deadline", Some("{")),
            ("GET", "/events?start_date=bad", None),
            ("POST", "/sync/ack", Some("{")),
        ],
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/todos/one",
            Some(&json!({"request_id":"cleanup-one","base_version":1}))
        )
        .status,
        200
    );

    let reference = call(&f, &s, &a, "GET", "/todos?due=today&time_zone=UTC", None);
    assert_eq!(reference.status, 200);
    let today = reference.body["reference"]["today"].as_str().unwrap();
    let now = reference.body["reference"]["as_of"].as_str().unwrap();
    let day = chrono::NaiveDate::parse_from_str(today, "%Y-%m-%d").unwrap();
    let yesterday = day.pred_opt().unwrap().to_string();
    let tomorrow = day.succ_opt().unwrap().to_string();
    for (id, deadline) in [
        ("a", date(today)),
        ("b", point(now)),
        ("c", date(&tomorrow)),
        ("d", Value::Null),
        ("e", date(&yesterday)),
    ] {
        assert_eq!(
            call(
                &f,
                &s,
                &a,
                "POST",
                "/todos",
                Some(&create(id, id, deadline))
            )
            .status,
            200
        );
    }
    assert_eq!(
        todo_ids(&call(
            &f,
            &s,
            &a,
            "GET",
            "/todos?due=today&time_zone=UTC",
            None
        )),
        ["a", "b"]
    );
    assert_eq!(
        todo_ids(&call(
            &f,
            &s,
            &a,
            "GET",
            "/todos?due=overdue&time_zone=UTC",
            None
        )),
        ["e", "b"]
    );
    assert_eq!(
        todo_ids(&call(
            &f,
            &s,
            &a,
            "GET",
            "/todos?due=future&time_zone=UTC",
            None
        )),
        ["c"]
    );
    assert_eq!(
        todo_ids(&call(
            &f,
            &s,
            &a,
            "GET",
            "/todos?due=none&time_zone=UTC",
            None
        )),
        ["d"]
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/todos/b/completion",
            Some(&json!({"request_id":"done","base_version":1,"completed":true}))
        )
        .status,
        200
    );
    assert!(
        todo_ids(&call(
            &f,
            &s,
            &a,
            "GET",
            "/todos?due=overdue&status=completed&time_zone=UTC",
            None
        ))
        .is_empty()
    );
    assert_eq!(
        todo_ids(&call(
            &f,
            &s,
            &a,
            "GET",
            "/todos?due=today&status=completed&time_zone=UTC",
            None
        )),
        ["b"]
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/todos/b/completion",
            Some(&json!({"request_id":"undone","base_version":2,"completed":false}))
        )
        .status,
        200
    );
    assert_eq!(
        todo_ids(&call(
            &f,
            &s,
            &a,
            "GET",
            "/todos?due=overdue&status=incomplete&time_zone=UTC",
            None
        )),
        ["e", "b"]
    );
    let before = f.snapshot();
    for path in [
        "/todos?due=today",
        "/todos?due=bad&time_zone=UTC",
        "/todos?due=none&due=all&time_zone=UTC",
        "/todos?time_zone=invalid",
        "/todos?due=all&time_zone=UTC&as_of=2026-01-01T00:00:00Z",
    ] {
        assert_eq!(call(&f, &s, &a, "GET", path, None).status, 400);
    }
    assert!(before == f.snapshot());
    for (id, ver) in [("a", 1), ("b", 3), ("c", 1), ("d", 1), ("e", 1)] {
        assert_eq!(
            call(
                &f,
                &s,
                &a,
                "DELETE",
                &format!("/todos/{id}"),
                Some(&json!({"request_id":format!("clean-{id}"),"base_version":ver}))
            )
            .status,
            200
        );
    }

    for (id, d) in [
        ("date", date("2026-11-01")),
        ("before", point("2026-11-01T03:59:59.999999999Z")),
        ("left", point("2026-11-01T04:00:00Z")),
        ("tie-a", point("2026-11-01T05:30:00.000000001Z")),
        ("tie-b", point("2026-11-01T05:30:00.000000001Z")),
        ("fold", point("2026-11-01T06:30:00Z")),
        ("last", point("2026-11-02T04:59:59.999999999Z")),
        ("right", point("2026-11-02T05:00:00Z")),
        ("none", Value::Null),
    ] {
        assert_eq!(
            call(&f, &s, &a, "POST", "/todos", Some(&create(id, id, d))).status,
            200
        );
    }
    let result = query(&f, &s, &a, "2026-11-01", "2026-11-02", "America/New_York");
    assert_eq!(
        todo_ids(&result),
        ["date", "left", "tie-a", "tie-b", "fold", "last"]
    );
    assert_eq!(
        todo_ids(&query(&f, &s, &a, "2026-11-01", "2026-11-02", "UTC")),
        ["date", "before", "left", "tie-a", "tie-b", "fold"]
    );
    let data = json!({"title":"event","time":{"type":"all_day","start_date":"2026-11-01","end_date":"2026-11-02"}});
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/events",
            Some(&json!({"request_id":"event","id":"date","base_version":0,"data":data}))
        )
        .status,
        200
    );
    let series = json!({"request_id":"series","id":"date","base_version":0,"data":data,"rule":{"frequency":"daily","interval":1,"weekdays":[],"ending":{"type":"count","count":2}}});
    assert_eq!(
        call(&f, &s, &a, "POST", "/event-series", Some(&series)).status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/event-series/date/instances/1",
            Some(&json!({"request_id":"cancel","base_version":1}))
        )
        .status,
        200
    );
    let result = query(&f, &s, &a, "2026-11-01", "2026-11-02", "America/New_York");
    assert_eq!(result.body["events"].as_array().unwrap().len(), 2);
    assert_eq!(
        todo_ids(&result),
        ["date", "left", "tie-a", "tie-b", "fold", "last"]
    );
    assert_eq!(
        query(&f, &s, &a, "2011-12-30", "2011-12-31", "Pacific/Apia").body["error"],
        "ambiguous_range_boundary"
    );

    // Disposable resource-limit rows bypass receipts to verify query caps cleanly.
    let c = f.connection();
    c.execute(
        "WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<10001)
        INSERT INTO todos(id,version,deleted,title,completed,deadline) SELECT printf('limit-%05d',x),1,0,'resource fixture',0,?1 FROM n",
        [date("2026-10-26").to_string()],
    )
    .unwrap();
    let r = call(&f, &s, &a, "GET", "/todos?due=all&time_zone=UTC", None);
    assert_eq!(r.body["error"], "todo_query_limit");
    assert!(r.body.get("todos").is_none());
    assert_eq!(
        query(&f, &s, &a, "2026-10-26", "2026-10-27", "UTC").body["error"],
        "todo_query_limit"
    );
    c.execute("DELETE FROM todos WHERE id='limit-10001'", [])
        .unwrap();
    assert_eq!(
        todo_ids(&query(&f, &s, &a, "2026-10-26", "2026-10-27", "UTC")).len(),
        10_000
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/events",
            Some(&json!({"request_id":"one-event","id":"event","base_version":0,
                "data":{"title":"event","time":{"type":"all_day","start_date":"2026-10-26","end_date":"2026-10-27"}}}))
        )
        .status,
        200
    );
    let r = query(&f, &s, &a, "2026-10-26", "2026-10-27", "UTC");
    assert_eq!(r.body["error"], "calendar_query_limit");
    assert!(r.body.get("events").is_none() && r.body.get("todos").is_none());
    s.stop();
}

#[test]
fn deadlines_wal_backup_restore_and_corruption_rejection() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    for id in ["live", "clear", "gone"] {
        assert_eq!(
            call(
                &f,
                &s,
                &a,
                "POST",
                "/todos",
                Some(&create(id, id, date("2026-10-26")))
            )
            .status,
            200
        );
    }
    assert_eq!(
        set(&f, &s, &a, "clear", &change("clear-action", 1, Value::Null)).status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/todos/gone",
            Some(&json!({"request_id":"delete","base_version":1}))
        )
        .status,
        200
    );
    let wal = f.connection();
    wal.pragma_update(None, "journal_mode", "WAL").unwrap();
    wal.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    wal.execute_batch("BEGIN; SELECT count(*) FROM todos")
        .unwrap();
    let frozen = change(
        "wal-deadline",
        1,
        point("2026-10-27T01:30:00.123456789+08:00"),
    );
    let success = set(&f, &s, &a, "live", &frozen);
    assert_eq!(success.status, 200);
    let stale = change("stale", 1, Value::Null);
    let conflict = set(&f, &s, &b, "live", &stale);
    assert_eq!(conflict.status, 409);

    let artifact = f.directory.path().join("snapshot");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    wal.execute_batch("ROLLBACK").unwrap();
    let bytes = artifact_bytes(&artifact);
    let old = f.generation();
    let restored = restore_fixture(&artifact, "restored");
    assert_ne!(restored.generation(), old);
    let ra = restored.add("new-A");
    let mut rs = Server::start(&restored);
    assert_eq!(
        call(&restored, &rs, &a, "GET", "/todos/live", None).status,
        401
    );
    assert_eq!(
        set(
            &restored,
            &rs,
            &ra,
            "live",
            &change("early", 2, Value::Null)
        )
        .body["error"],
        "baseline_required"
    );
    let mut ta = Terminal::new(&restored, &rs, ra.clone());
    ta.sync(&restored, &rs);
    assert!(ta.item("todo", "live") == &success.body["todo"]);
    assert!(ta.item("todo", "clear").get("deadline").is_none());
    assert_eq!(ta.item("todo", "gone")["deleted"], true);
    let update = change("after-restore", 2, date("2026-12-31"));
    let result = set(&restored, &rs, &ra, "live", &update);
    assert_eq!(result.status, 200);
    rs.stop();
    let mut next = Server::start(&restored);
    assert!(set(&restored, &next, &ra, "live", &update).body == result.body);
    next.stop();
    assert!(set(&f, &s, &a, "live", &frozen).body == success.body);
    assert!(set(&f, &s, &b, "live", &stale).body == conflict.body);
    s.stop();

    assert_corruptions_rejected(
        &f,
        &artifact,
        &[
            (
                "null-deadline",
                "UPDATE todos SET deadline=NULL WHERE id='live'",
            ),
            (
                "history-null",
                "UPDATE sync_changes SET deadline=NULL WHERE todo_id='live' AND version=1",
            ),
            (
                "invalid-date",
                "UPDATE todos SET deadline='{\"type\":\"date\",\"date\":\"2026-02-30\"}' WHERE id='live'; UPDATE sync_changes SET deadline='{\"type\":\"date\",\"date\":\"2026-02-30\"}' WHERE todo_id='live' AND version=2",
            ),
            (
                "bad-zone",
                "UPDATE sync_changes SET deadline=json_set(deadline,'$.time_zone','invalid') WHERE todo_id='live' AND version=2",
            ),
            (
                "bad-req",
                "UPDATE todo_requests SET request_json=json_set(request_json,'$.operation.deadline',NULL) WHERE request_id='wal-deadline'",
            ),
            (
                "bad-res",
                "UPDATE todo_requests SET response_json=json_remove(response_json,'$.todo.deadline') WHERE request_id='live'",
            ),
            (
                "bad-conflict",
                "UPDATE todo_requests SET response_json=json_remove(response_json,'$.current.deadline') WHERE request_id='stale'",
            ),
            (
                "deleted-deadline",
                "UPDATE sync_changes SET deadline='{\"type\":\"date\",\"date\":\"2026-10-26\"}' WHERE todo_id='gone' AND deleted=1",
            ),
            ("drop-col", "ALTER TABLE todos DROP COLUMN deadline"),
        ],
    );
    assert!(artifact_bytes(&artifact) == bytes);
    assert_no_pending(&f);
    assert_no_pending(&restored);
}
