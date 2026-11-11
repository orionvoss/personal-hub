use super::*;

#[test]
fn deadlines_concurrent_title_completion_delete_and_mid_sql_rollback_share_one_version() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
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
    s.stop();
    let mut next = Server::start(&f);
    assert_ne!(next.pid, pid);
    assert_eq!(f.generation(), genid);
    assert!(f.snapshot() == before);
    assert!(call(&f, &next, &a, "POST", "/todos", Some(&original)).body == results.0.body);
    next.stop();
}

#[test]
fn deadline_page_keepalive_connections_drain_before_database_close_and_restart() {
    use std::io::{BufRead, BufReader, Read};
    use std::net::TcpStream;
    let f = Fixture::new();
    let a = f.add("A");
    let generation = f.generation();
    let credential = fs::read_to_string(&a).unwrap();
    for _ in 0..10 {
        let mut s = Server::start(&f);
        let mut streams = Vec::new();
        for _ in 0..8 {
            let mut stream = TcpStream::connect(&s.address).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            write!(stream,"GET /todos?due=all&time_zone=UTC HTTP/1.1\r\nHost: {}\r\n{}\r\nX-Personal-Hub-Generation: {}\r\nX-Personal-Hub-Sync-Protocol: 14\r\nConnection: keep-alive\r\n\r\n",s.address,credential.trim_end(),generation).unwrap();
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
        // Keep every real connection alive until the process exits normally.
        s.stop();
        drop(streams);
        assert_eq!(f.generation(), generation);
    }
}
