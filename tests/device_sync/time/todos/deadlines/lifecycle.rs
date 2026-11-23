use super::*;
use std::io::{BufRead, BufReader, Read};
use std::net::TcpStream;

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
