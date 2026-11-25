//! Formal todo acceptance: real HTTP, independent SQL and actual process restarts.
use super::*;

mod deadlines;
mod execution;
mod planning;
mod recovery;

fn create(key: &str, id: &str, title: &str) -> Value {
    json!({"request_id":key, "id":id, "base_version":0, "title":title})
}

fn title(key: &str, base: i64, title: &str) -> Value {
    json!({"request_id":key, "base_version":base, "title":title})
}

fn completed(key: &str, base: i64, value: bool) -> Value {
    json!({"request_id":key, "base_version":base, "completed":value})
}

fn remove(key: &str, base: i64) -> Value {
    json!({"request_id":key, "base_version":base})
}

fn post(f: &Fixture, s: &Server, h: &Path, body: &Value) -> Response {
    call(f, s, h, "POST", "/todos", Some(body))
}

fn edit(f: &Fixture, s: &Server, h: &Path, id: &str, body: &Value) -> Response {
    call(f, s, h, "PUT", &format!("/todos/{id}/title"), Some(body))
}

fn complete(f: &Fixture, s: &Server, h: &Path, id: &str, body: &Value) -> Response {
    call(
        f,
        s,
        h,
        "PUT",
        &format!("/todos/{id}/completion"),
        Some(body),
    )
}

fn drop_todo(f: &Fixture, s: &Server, h: &Path, id: &str, body: &Value) -> Response {
    call(f, s, h, "DELETE", &format!("/todos/{id}"), Some(body))
}

#[test]
fn two_terminals_use_formal_todos_filters_explicit_targets_and_typed_shared_history() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    assert_eq!(f.count("SELECT count(*) FROM todos"), 0);
    let mut ca = Terminal::new(&f, &s, a.clone());
    let mut cb = Terminal::new(&f, &s, b.clone());
    let initial = post(
        &f,
        &s,
        &a,
        &create("shared", "one", "模拟 Unicode 🦀 'title'\nsecond line"),
    );
    assert_eq!(initial.status, 200);
    assert_eq!(initial.body["todo"]["completed"], false);
    assert_eq!(initial.body["todo"]["version"], 1);
    cb.sync(&f, &s);
    assert!(cb.item("todo", "one") == &initial.body["todo"]);
    assert_eq!(
        post(&f, &s, &a, &create("other", "aaa", "independent")).status,
        200
    );
    // Same record ID and same request key belong to a separate legacy namespace.
    assert_eq!(
        push(&f, &s, &a, &put("shared", "one", 0, "legacy fixture")).status,
        200
    );
    assert_eq!(call(&f, &s, &b, "GET", "/todos/one", None).status, 200);
    assert_eq!(
        edit(&f, &s, &b, "one", &title("title", 1, "changed by B")).status,
        200
    );
    let target = completed("complete", 2, true);
    let done = complete(&f, &s, &b, "one", &target);
    assert_eq!(done.status, 200);
    let before = f.snapshot();
    assert!(complete(&f, &s, &b, "one", &target).body == done.body);
    assert!(f.snapshot() == before);
    ca.sync(&f, &s);
    assert_eq!(ca.item("todo", "one")["completed"], true);
    assert_eq!(ca.item("todo", "one")["version"], 3);
    assert_eq!(ca.item("record", "one")["version"], 1);
    let all = call(&f, &s, &a, "GET", "/todos?status=all", None);
    let ids: Vec<_> = all.body["todos"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["aaa", "one"]);
    assert_eq!(
        call(&f, &s, &a, "GET", "/todos?status=completed", None).body["todos"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        call(&f, &s, &a, "GET", "/todos?status=incomplete", None).body["todos"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // A new key setting the same target still advances exactly once.
    let same = complete(&f, &s, &a, "one", &completed("same-state", 3, true));
    assert_eq!(same.status, 200);
    assert_eq!(same.body["todo"]["version"], 4);
    assert_eq!(same.body["todo"]["completed"], true);
    let undo = completed("undo", 4, false);
    let undone = complete(&f, &s, &a, "one", &undo);
    assert_eq!(undone.status, 200);
    assert!(complete(&f, &s, &a, "one", &undo).body == undone.body);
    cb.sync(&f, &s);
    assert_eq!(cb.item("todo", "one")["completed"], false);
    assert_eq!(cb.item("todo", "one")["version"], 5);
    let gone = drop_todo(&f, &s, &b, "one", &remove("delete", 5));
    assert_eq!(gone.status, 200);
    ca.sync(&f, &s);
    assert_eq!(ca.item("todo", "one")["deleted"], true);
    assert_eq!(ca.item("todo", "one")["title"], Value::Null);
    assert_eq!(call(&f, &s, &a, "GET", "/todos/one", None).status, 404);
    assert_eq!(
        call(&f, &s, &a, "GET", "/todos", None).body["todos"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    for (method, path, body) in [
        (
            "POST",
            "/todos",
            create("recreate", "one", "no resurrection"),
        ),
        (
            "PUT",
            "/todos/one/title",
            title("old", 1, "old offline state"),
        ),
        (
            "PUT",
            "/todos/one/completion",
            completed("latest", 6, false),
        ),
        ("DELETE", "/todos/one", remove("again", 6)),
    ] {
        let response = call(&f, &s, &a, method, path, Some(&body));
        assert_eq!(response.status, 409);
        assert_eq!(response.body["error"], "todo_deleted");
    }
    assert_eq!(f.count("SELECT version FROM todos WHERE id='one'"), 6);
    // Generic put/delete cannot touch the todo even with matching IDs.
    assert_eq!(
        push(&f, &s, &a, &put("legacy-edit", "one", 1, "arbitrary text")).status,
        200
    );
    assert_eq!(f.count("SELECT version FROM todos WHERE id='one'"), 6);
    assert_eq!(
        call(&f, &s, &a, "GET", "/todos/aaa", None).body["todo"]["version"],
        1
    );
    // Process restart retains revocations, tombstones, cached conflicts and ack cursor.
    let stale_conflict = title("stale-conflict", 0, "not committed");
    let conflict = edit(&f, &s, &b, "aaa", &stale_conflict);
    assert_eq!(conflict.status, 409);
    let c = f.add("C");
    assert_eq!(
        post(&f, &s, &c, &create("c-seed", "c-todo", "kept")).status,
        200
    );
    assert!(f.admin(&["device", "revoke", "C"]).status.success());

    let sc = f.count("SELECT count(*) FROM sync_changes");
    let rc = f.count("SELECT count(*) FROM todo_requests");
    let c_body = create("conc-same", "conc-one", "once");
    let (l, r) = thread::scope(|scope| {
        let l = scope.spawn(|| post(&f, &s, &a, &c_body));
        let r = scope.spawn(|| post(&f, &s, &a, &c_body));
        (l.join().unwrap(), r.join().unwrap())
    });
    assert_eq!(l.status, 200);
    assert_eq!(r.status, 200);
    assert!(l.body == r.body);
    assert_eq!(f.count("SELECT count(*) FROM sync_changes"), sc + 1);
    assert_eq!(f.count("SELECT count(*) FROM todo_requests"), rc + 1);
    let reordered =
        r#" { "title":"once","base_version":0,"id":"conc-one","request_id":"conc-same" } "#;
    assert!(
        request_text(&f, &s.address, Some(&a), "POST", "/todos", Some(reordered)).body == l.body
    );
    let reused = post(&f, &s, &a, &create("conc-same", "conc-two", "different"));
    assert_eq!(reused.status, 409);
    assert_eq!(reused.body["error"], "idempotency_key_reused");
    assert_eq!(
        edit(&f, &s, &a, "conc-one", &title("conc-same", 1, "other")).body["error"],
        "idempotency_key_reused"
    );
    assert_eq!(
        complete(&f, &s, &a, "conc-one", &completed("conc-same", 1, true)).body["error"],
        "idempotency_key_reused"
    );
    assert_eq!(
        drop_todo(&f, &s, &a, "conc-one", &remove("conc-same", 1)).body["error"],
        "idempotency_key_reused"
    );
    assert_eq!(
        post(&f, &s, &b, &create("conc-same", "conc-two", "other device")).status,
        200
    );
    assert_eq!(
        push(
            &f,
            &s,
            &a,
            &put("conc-same", "conc-one", 0, "separate legacy namespace")
        )
        .status,
        200
    );
    let r_left = title("conc-race-a", 1, "A");
    let r_right = completed("conc-race-b", 1, true);
    let (rl, rr) = thread::scope(|scope| {
        let rl = scope.spawn(|| edit(&f, &s, &a, "conc-one", &r_left));
        let rr = scope.spawn(|| complete(&f, &s, &b, "conc-one", &r_right));
        (rl.join().unwrap(), rr.join().unwrap())
    });
    assert!((rl.status == 200 && rr.status == 409) || (rl.status == 409 && rr.status == 200));
    assert_eq!(f.count("SELECT version FROM todos WHERE id='conc-one'"), 2);
    assert_eq!(
        f.count("SELECT count(*) FROM sync_changes WHERE todo_id='conc-one'"),
        2
    );
    let conc_snap = f.snapshot();
    assert!(edit(&f, &s, &a, "conc-one", &r_left).body == rl.body);
    assert!(complete(&f, &s, &b, "conc-one", &r_right).body == rr.body);
    assert!(f.snapshot() == conc_snap);

    for id in ["conc-edit", "conc-complete", "conc-delete"] {
        assert_eq!(post(&f, &s, &a, &create(id, id, "seed")).status, 200);
    }
    f.connection()
        .execute_batch(
            "CREATE TRIGGER fail_todo_receipt BEFORE INSERT ON todo_requests
        WHEN NEW.request_id LIKE 'conc-fail-%' BEGIN SELECT RAISE(ABORT,'acceptance rollback'); END;",
        )
        .unwrap();
    let before = f.snapshot();
    let requests = [
        (
            "POST",
            "/todos",
            create("conc-fail-create", "conc-new", "rollback"),
        ),
        (
            "PUT",
            "/todos/conc-edit/title",
            title("conc-fail-title", 1, "rollback"),
        ),
        (
            "PUT",
            "/todos/conc-complete/completion",
            completed("conc-fail-complete", 1, true),
        ),
        (
            "DELETE",
            "/todos/conc-delete",
            remove("conc-fail-delete", 1),
        ),
    ];
    for (method, path, body) in &requests {
        assert_eq!(call(&f, &s, &a, method, path, Some(body)).status, 500);
        assert!(
            f.snapshot() == before,
            "independent disk state did not roll back"
        );
    }
    f.connection()
        .execute_batch("DROP TRIGGER fail_todo_receipt")
        .unwrap();
    for (method, path, body) in &requests {
        let success = call(&f, &s, &a, method, path, Some(body));
        assert_eq!(success.status, 200);
        let snap = f.snapshot();
        assert!(call(&f, &s, &a, method, path, Some(body)).body == success.body);
        assert!(f.snapshot() == snap);
    }

    ca.sync(&f, &s);
    let state = f.snapshot();
    let generation = f.generation();
    let pid = s.pid;
    s.stop();
    let mut next = Server::start(&f);
    assert_ne!(pid, next.pid);
    assert!(f.snapshot() == state && f.generation() == generation);
    assert_eq!(call(&f, &next, &c, "GET", "/todos", None).status, 401);
    assert_eq!(
        edit(&f, &next, &b, "aaa", &stale_conflict).body,
        conflict.body
    );
    assert_eq!(
        drop_todo(&f, &next, &b, "one", &remove("delete", 5)).body,
        gone.body
    );
    assert_eq!(
        call(&f, &next, &a, "GET", "/devices/me", None).body["acknowledged_cursor"],
        ca.cursor
    );
    next.stop();
    f.assert_no_credentials_in_logs(&next.log, &[&a, &b, &c]);
    let log = fs::read_to_string(&next.log).unwrap();
    assert!(
        !log.contains("changed by B") && !log.contains("模拟 Unicode"),
        "todo text leaked to logs"
    );
}

#[test]
fn titles_unicode_byte_boundaries_strict_inputs_authentication_and_protocol_gates() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    for value in ["", " \t\r\n", "\u{2003}\u{3000}", "x\0y"] {
        assert_eq!(
            post(&f, &s, &a, &create("invalid", "id", value)).status,
            400
        );
    }
    for value in ["a".repeat(1025), "🦀".repeat(257)] {
        assert_eq!(
            post(&f, &s, &a, &create("invalid", "id", &value)).status,
            400
        );
    }
    for (id, value) in [
        ("ascii", "a".repeat(1024)),
        ("unicode", "🦀".repeat(256)),
        ("one", "中".to_owned()),
        ("exact", "  e\u{301} \n".to_owned()),
    ] {
        assert_eq!(post(&f, &s, &a, &create(id, id, &value)).status, 200);
        assert!(
            call(&f, &s, &a, "GET", &format!("/todos/{id}"), None).body["todo"]["title"] == value
        );
    }
    for body in [
        create("", "bad", "title"),
        create("id", "bad.id", "title"),
        create("id", &"a".repeat(65), "title"),
        json!({"request_id":"i","id":"i","base_version":1,"title":"valid"}),
        json!({"request_id":"i","id":"i","base_version":0,"title":3}),
        json!({"request_id":"i","id":"i","base_version":0,"title":"valid","device_id":"B"}),
        json!({"request_id":"i","id":"i","base_version":0,"title":"valid","completed":"true"}),
        json!({"request_id":"i","id":"i","base_version":0.5,"title":"valid"}),
    ] {
        assert_eq!(post(&f, &s, &a, &body).status, 400);
    }
    for raw in [
        r#"{"request_id":"x","request_id":"y","id":"x","base_version":0,"title":"ok"}"#,
        r#"{"request_id":"x","id":"x","base_version":0,"title":"ok","title":"other"}"#,
        r#"{"request_id":"x","id":"x","base_version":0,"title":"\ud800"}"#,
        "{}",
        "[]",
        "null",
    ] {
        assert_eq!(
            request_text(&f, &s.address, Some(&a), "POST", "/todos", Some(raw)).status,
            400
        );
    }
    for (method, path, body) in [
        (
            "PUT",
            "/todos/one/title",
            json!({"request_id":"bad","base_version":1,"title":" " }),
        ),
        (
            "PUT",
            "/todos/one/title",
            json!({"request_id":"bad","base_version":1,"title":false}),
        ),
        (
            "PUT",
            "/todos/one/title",
            json!({"request_id":"bad","base_version":1,"title":"ok","id":"other"}),
        ),
        (
            "PUT",
            "/todos/one/completion",
            json!({"request_id":"bad","base_version":1,"completed":"true"}),
        ),
        (
            "PUT",
            "/todos/one/completion",
            json!({"request_id":"bad","base_version":1,"completed":null}),
        ),
        (
            "PUT",
            "/todos/one/completion",
            json!({"request_id":"bad","base_version":-1,"completed":true}),
        ),
        (
            "DELETE",
            "/todos/one",
            json!({"request_id":"bad","base_version":1,"completed":true}),
        ),
        ("DELETE", "/todos/bad.id", remove("bad", 1)),
    ] {
        assert_eq!(call(&f, &s, &a, method, path, Some(&body)).status, 400);
    }
    for path in [
        "/todos?status=x",
        "/todos?status=all&status=completed",
        "/todos?limit=1",
        "/todos/bad.id",
        "/todos/%FF",
    ] {
        assert_eq!(call(&f, &s, &a, "GET", path, None).status, 400);
    }
    assert_eq!(call(&f, &s, &a, "GET", "/todos/missing", None).status, 404);
    assert_eq!(
        post(&f, &s, &a, &create("long", &"z".repeat(64), "valid")).status,
        200
    );
    let before = f.snapshot();
    let generation = f.generation();
    assert_http_gates(
        &f,
        &s,
        &a,
        &[
            ("GET", "/todos", None),
            ("GET", "/todos/one", None),
            ("GET", "/todos/%FF", None),
            (
                "POST",
                "/todos",
                Some(&create("forbidden", "new", "blocked").to_string()),
            ),
            (
                "PUT",
                "/todos/one/title",
                Some(&title("forbidden", 1, "blocked").to_string()),
            ),
            (
                "PUT",
                "/todos/one/completion",
                Some(&completed("forbidden", 1, true).to_string()),
            ),
            (
                "DELETE",
                "/todos/one",
                Some(&remove("forbidden", 1).to_string()),
            ),
        ],
    );
    assert_eq!(
        request_headers(
            &f,
            &s.address,
            Some(&a),
            "GET",
            "/todos",
            None,
            (Some("bad"), None)
        )
        .body["error"],
        "invalid_sync_generation"
    );
    for (path, body) in [
        ("/todos/%FF/title", title("bad-path", 1, "valid")),
        ("/todos/%FF/completion", completed("bad-path", 1, true)),
    ] {
        assert_eq!(
            call(&f, &s, &a, "PUT", path, Some(&body)).body["error"],
            "invalid_todo_id"
        );
        assert_eq!(
            request_headers(&f, &s.address, None, "PUT", path, None, (None, None)).status,
            401
        );
    }
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/todos/%FF",
            Some(&remove("bad-path", 1))
        )
        .body["error"],
        "invalid_todo_id"
    );
    // Old clients cannot read partial streams, push records, or acknowledge mixed history.
    for (method, path, body) in [
        ("GET", "/sync/changes", None),
        ("POST", "/sync/ack", Some(json!({"cursor":0}))),
        (
            "POST",
            "/sync/push",
            Some(put("old", "record", 0, "legacy")),
        ),
    ] {
        let body = body.map(|v| v.to_string());
        assert_eq!(
            request_headers(
                &f,
                &s.address,
                Some(&a),
                method,
                path,
                body.as_deref(),
                (Some(&generation), None)
            )
            .body["error"],
            "sync_protocol_upgrade_required"
        );
    }
    let auth = fs::read_to_string(&a).unwrap();
    for (name, extra) in [
        (
            "double-generation",
            format!(
                "X-Personal-Hub-Generation: {generation}\nX-Personal-Hub-Generation: {generation}\n"
            ),
        ),
        (
            "double-protocol",
            "X-Personal-Hub-Sync-Protocol: 2\n".to_owned(),
        ),
    ] {
        let header = f.header(name, &format!("{auth}{extra}"));
        let r = request_text_generation(
            &f,
            &s.address,
            Some(&header),
            "GET",
            "/todos",
            None,
            Some(&generation),
        );
        assert_eq!(
            r.body["error"],
            if name == "double-generation" {
                "invalid_sync_generation"
            } else {
                "sync_protocol_upgrade_required"
            }
        );
    }
    assert!(
        f.snapshot() == before,
        "invalid requests changed persisted state"
    );
    assert!(f.admin(&["device", "revoke", "A"]).status.success());
    for path in ["/todos", "/todos/one"] {
        assert_eq!(call(&f, &s, &a, "GET", path, None).status, 401);
    }
    assert_eq!(post(&f, &s, &a, &create("one", "one", "中")).status, 401);
    assert_eq!(call(&f, &s, &b, "GET", "/todos", None).status, 200);
    s.stop();
}
