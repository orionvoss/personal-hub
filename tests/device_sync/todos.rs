//! Formal todo acceptance: real HTTP, independent SQL and actual process restarts.
use super::backup_restore::{
    artifact_bytes, assert_no_pending, backup_command, backup_ok, historical_state, read_snapshot,
};
use super::*;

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
fn todo(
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
    todo(f, s, h, "POST", "/todos", Some(body))
}
fn edit(f: &Fixture, s: &Server, h: &Path, id: &str, body: &Value) -> Response {
    todo(f, s, h, "PUT", &format!("/todos/{id}/title"), Some(body))
}
fn complete(f: &Fixture, s: &Server, h: &Path, id: &str, body: &Value) -> Response {
    todo(
        f,
        s,
        h,
        "PUT",
        &format!("/todos/{id}/completion"),
        Some(body),
    )
}
fn drop_todo(f: &Fixture, s: &Server, h: &Path, id: &str, body: &Value) -> Response {
    todo(f, s, h, "DELETE", &format!("/todos/{id}"), Some(body))
}

// Each simulated terminal pins a generation via /devices/me, retains all typed
// snapshots including tombstones, applies pages before ack, and never changes
// generation or resubmits an old queue on a mismatch.
pub(super) struct Terminal {
    pub(super) header: PathBuf,
    pub(super) cursor: i64,
    pub(super) state: HashMap<(String, String), Value>,
}
impl Terminal {
    pub(super) fn new(f: &Fixture, s: &Server, header: PathBuf) -> Self {
        let me = todo(f, s, &header, "GET", "/devices/me", None);
        assert_eq!(me.status, 200);
        f.generations.lock().unwrap().insert(
            header.clone(),
            me.body["sync_generation"].as_str().unwrap().to_owned(),
        );
        Self {
            header,
            cursor: 0,
            state: HashMap::new(),
        }
    }
    pub(super) fn sync(&mut self, f: &Fixture, s: &Server) {
        loop {
            let page = pull(f, s, &self.header, self.cursor, 2);
            assert_eq!(page.status, 200);
            for event in page.body["changes"].as_array().unwrap() {
                let kind = event["entity_type"].as_str().unwrap();
                assert!(
                    matches!(kind, "todo" | "record" | "event" | "series"),
                    "unsupported business event"
                );
                let snapshot = &event[kind];
                let id = snapshot["id"].as_str().unwrap();
                self.state
                    .insert((kind.to_owned(), id.to_owned()), snapshot.clone());
            }
            let cursor = page.body["next_cursor"].as_i64().unwrap();
            assert_eq!(
                todo(
                    f,
                    s,
                    &self.header,
                    "POST",
                    "/sync/ack",
                    Some(&json!({"cursor":cursor}))
                )
                .status,
                200
            );
            self.cursor = cursor;
            if page.body["has_more"] == false {
                break;
            }
        }
    }
    pub(super) fn item(&self, kind: &str, id: &str) -> &Value {
        &self.state[&(kind.to_owned(), id.to_owned())]
    }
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
    assert_eq!(todo(&f, &s, &b, "GET", "/todos/one", None).status, 200);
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
    let all = todo(&f, &s, &a, "GET", "/todos?status=all", None);
    let ids: Vec<_> = all.body["todos"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["aaa", "one"]);
    assert_eq!(
        todo(&f, &s, &a, "GET", "/todos?status=completed", None).body["todos"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        todo(&f, &s, &a, "GET", "/todos?status=incomplete", None).body["todos"]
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
    assert_eq!(todo(&f, &s, &a, "GET", "/todos/one", None).status, 404);
    assert_eq!(
        todo(&f, &s, &a, "GET", "/todos", None).body["todos"]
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
        let response = todo(&f, &s, &a, method, path, Some(&body));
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
        todo(&f, &s, &a, "GET", "/todos/aaa", None).body["todo"]["version"],
        1
    );
    let backup = f.directory.path().join("checked-todos");
    backup_ok(&f, "create", &f.db, Some(&backup));
    s.stop();
    f.assert_no_credentials_in_logs(&s.log, &[&a, &b]);
    let log = fs::read_to_string(&s.log).unwrap();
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
            todo(&f, &s, &a, "GET", &format!("/todos/{id}"), None).body["todo"]["title"] == value
        );
    }
    for body in [
        create("", "bad", "title"),
        create("id", "bad.id", "title"),
        create("id", &"a".repeat(65), "title"),
        json!({"request_id":"i","id":"i","base_version":1,"title":"valid"}),
        json!({"request_id":"i","id":"i","base_version":0,"title":3}),
        json!({"request_id":"i","id":"i","base_version":0,"title":"valid","device_id":"B"}),
        json!({"request_id":"i","id":"i","base_version":0,"title":"valid","completed":true}),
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
        assert_eq!(todo(&f, &s, &a, method, path, Some(&body)).status, 400);
    }
    for path in [
        "/todos?status=x",
        "/todos?status=all&status=completed",
        "/todos?limit=1",
        "/todos/bad.id",
        "/todos/%FF",
    ] {
        assert_eq!(todo(&f, &s, &a, "GET", path, None).status, 400);
    }
    assert_eq!(todo(&f, &s, &a, "GET", "/todos/missing", None).status, 404);
    assert_eq!(
        post(&f, &s, &a, &create("long", &"z".repeat(64), "valid")).status,
        200
    );
    let wrong = f.header(
        "wrong.header",
        &format!("Authorization: Bearer phub1.A.{}\n", "0".repeat(64)),
    );
    let before = f.snapshot();
    let generation = f.generation();
    for (method, path, body) in [
        ("GET", "/todos", None),
        ("GET", "/todos/one", None),
        ("GET", "/todos/%FF", None),
        (
            "POST",
            "/todos",
            Some(create("forbidden", "new", "blocked")),
        ),
        (
            "PUT",
            "/todos/one/title",
            Some(title("forbidden", 1, "blocked")),
        ),
        (
            "PUT",
            "/todos/one/completion",
            Some(completed("forbidden", 1, true)),
        ),
        ("DELETE", "/todos/one", Some(remove("forbidden", 1))),
    ] {
        for header in [None, Some(wrong.as_path())] {
            assert_eq!(
                request_headers(
                    &f,
                    &s.address,
                    header,
                    method,
                    path,
                    body.as_ref().map(Value::to_string).as_deref(),
                    (None, None)
                )
                .status,
                401
            );
        }
        assert_eq!(
            request_headers(&f, &s.address, Some(&a), method, path, None, (None, None)).body["error"],
            "sync_generation_required"
        );
        assert_eq!(
            request_headers(
                &f,
                &s.address,
                Some(&a),
                method,
                path,
                None,
                (Some("bad"), None)
            )
            .body["error"],
            "invalid_sync_generation"
        );
        assert_eq!(
            request_headers(
                &f,
                &s.address,
                Some(&a),
                method,
                path,
                None,
                (Some(&"f".repeat(64)), Some("2"))
            )
            .body["error"],
            "sync_generation_mismatch"
        );
        for protocol in [None, Some("1"), Some("2"), Some("bad")] {
            let r = request_headers(
                &f,
                &s.address,
                Some(&a),
                method,
                path,
                None,
                (Some(&generation), protocol),
            );
            assert_eq!(r.status, 409);
            assert_eq!(r.body["error"], "sync_protocol_upgrade_required");
        }
    }
    for (path, body) in [
        ("/todos/%FF/title", title("bad-path", 1, "valid")),
        ("/todos/%FF/completion", completed("bad-path", 1, true)),
    ] {
        assert_eq!(
            todo(&f, &s, &a, "PUT", path, Some(&body)).body["error"],
            "invalid_todo_id"
        );
        assert_eq!(
            request_headers(&f, &s.address, None, "PUT", path, None, (None, None)).status,
            401
        );
    }
    assert_eq!(
        todo(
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
        assert_eq!(todo(&f, &s, &a, "GET", path, None).status, 401);
    }
    assert_eq!(post(&f, &s, &a, &create("one", "one", "中")).status, 401);
    assert_eq!(todo(&f, &s, &b, "GET", "/todos", None).status, 200);
    s.stop();
}

#[test]
fn todo_retries_namespaces_and_concurrent_version_competition_commit_once() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    let body = create("same", "one", "once");
    let (l, r) = thread::scope(|scope| {
        let l = scope.spawn(|| post(&f, &s, &a, &body));
        let r = scope.spawn(|| post(&f, &s, &a, &body));
        (l.join().unwrap(), r.join().unwrap())
    });
    assert_eq!(l.status, 200);
    assert_eq!(r.status, 200);
    assert!(l.body == r.body);
    assert_eq!(f.count("SELECT count(*) FROM sync_changes"), 1);
    assert_eq!(f.count("SELECT count(*) FROM todo_requests"), 1);
    let reordered = r#" { "title":"once","base_version":0,"id":"one","request_id":"same" } "#;
    assert!(
        request_text(&f, &s.address, Some(&a), "POST", "/todos", Some(reordered)).body == l.body
    );
    let reused = post(&f, &s, &a, &create("same", "two", "different"));
    assert_eq!(reused.status, 409);
    assert_eq!(reused.body["error"], "idempotency_key_reused");
    // Different interfaces share the todo key, preventing cached response type confusion.
    assert_eq!(
        edit(&f, &s, &a, "one", &title("same", 1, "other")).body["error"],
        "idempotency_key_reused"
    );
    assert_eq!(
        complete(&f, &s, &a, "one", &completed("same", 1, true)).body["error"],
        "idempotency_key_reused"
    );
    assert_eq!(
        drop_todo(&f, &s, &a, "one", &remove("same", 1)).body["error"],
        "idempotency_key_reused"
    );
    assert_eq!(
        post(&f, &s, &b, &create("same", "two", "other device")).status,
        200
    );
    assert_eq!(
        push(
            &f,
            &s,
            &a,
            &put("same", "one", 0, "separate legacy namespace")
        )
        .status,
        200
    );
    let left = title("race-a", 1, "A");
    let right = completed("race-b", 1, true);
    let (l, r) = thread::scope(|scope| {
        let l = scope.spawn(|| edit(&f, &s, &a, "one", &left));
        let r = scope.spawn(|| complete(&f, &s, &b, "one", &right));
        (l.join().unwrap(), r.join().unwrap())
    });
    assert!((l.status == 200 && r.status == 409) || (l.status == 409 && r.status == 200));
    assert_eq!(f.count("SELECT version FROM todos WHERE id='one'"), 2);
    assert_eq!(
        f.count("SELECT count(*) FROM sync_changes WHERE todo_id='one'"),
        2
    );
    let snapshot = f.snapshot();
    assert!(edit(&f, &s, &a, "one", &left).body == l.body);
    assert!(complete(&f, &s, &b, "one", &right).body == r.body);
    assert!(f.snapshot() == snapshot);
    s.stop();
}

#[test]
fn actual_sql_failure_rolls_back_todo_state_history_receipts_and_sequence_then_same_key_retries() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    for id in ["edit", "complete", "delete"] {
        assert_eq!(post(&f, &s, &a, &create(id, id, "seed")).status, 200);
    }
    f.connection()
        .execute_batch(
            "CREATE TRIGGER fail_todo_receipt BEFORE INSERT ON todo_requests
        WHEN NEW.request_id LIKE 'fail-%' BEGIN SELECT RAISE(ABORT,'acceptance rollback'); END;",
        )
        .unwrap();
    let before = f.snapshot();
    let requests = [
        ("POST", "/todos", create("fail-create", "new", "rollback")),
        (
            "PUT",
            "/todos/edit/title",
            title("fail-title", 1, "rollback"),
        ),
        (
            "PUT",
            "/todos/complete/completion",
            completed("fail-complete", 1, true),
        ),
        ("DELETE", "/todos/delete", remove("fail-delete", 1)),
    ];
    for (method, path, body) in &requests {
        assert_eq!(todo(&f, &s, &a, method, path, Some(body)).status, 500);
        assert!(
            f.snapshot() == before,
            "independent disk state did not roll back"
        );
    }
    f.connection()
        .execute_batch("DROP TRIGGER fail_todo_receipt")
        .unwrap();
    for (method, path, body) in &requests {
        let success = todo(&f, &s, &a, method, path, Some(body));
        assert_eq!(success.status, 200);
        let state = f.snapshot();
        assert!(todo(&f, &s, &a, method, path, Some(body)).body == success.body);
        assert!(f.snapshot() == state);
    }
    let state = f.snapshot();
    let pid = s.pid;
    s.stop();
    let mut next = Server::start(&f);
    assert_ne!(pid, next.pid);
    assert!(f.snapshot() == state);
    next.stop();
    println!(
        "PASS todo rollback: real SQL failure after state/event writes; independent rows, receipts and sequence unchanged; same-key retry and new process verified"
    );
}

pub(super) fn todo_history(connection: &Connection) -> Vec<Vec<String>> {
    let mut history = historical_state(connection);
    for sql in [
        "SELECT json_array(id,version,deleted,title,completed) FROM todos ORDER BY id",
        "SELECT json_array(sequence,entity_type,todo_id,title,completed) FROM sync_changes ORDER BY sequence",
        "SELECT json_array(device_id,request_id,request_json,response_status,response_json) FROM todo_requests ORDER BY device_id,request_id",
    ] {
        history.push(
            connection
                .prepare(sql)
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap(),
        );
    }
    history
}

#[test]
fn todo_backup_restore_reauthorizes_two_terminals_and_keeps_new_history_across_process_restart() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut original = Server::start(&f);
    let old_create = create("original-create", "live", "at backup");
    assert_eq!(post(&f, &original, &a, &old_create).status, 200);
    assert_eq!(
        edit(
            &f,
            &original,
            &b,
            "live",
            &title("original-title", 1, "backup version")
        )
        .status,
        200
    );
    assert_eq!(
        complete(
            &f,
            &original,
            &b,
            "live",
            &completed("original-complete", 2, true)
        )
        .status,
        200
    );
    assert_eq!(
        post(
            &f,
            &original,
            &a,
            &create("gone-create", "gone", "deleted before backup")
        )
        .status,
        200
    );
    assert_eq!(
        drop_todo(&f, &original, &a, "gone", &remove("gone-delete", 1)).status,
        200
    );
    // Identical raw IDs must survive as distinct types in the restored baseline.
    assert_eq!(
        push(
            &f,
            &original,
            &a,
            &put("original-create", "live", 0, "legacy fixture")
        )
        .status,
        200
    );
    let old_conflict = title("original-conflict", 1, "stale");
    assert_eq!(edit(&f, &original, &a, "live", &old_conflict).status, 409);
    let old_generation = f.generation();
    let mut before_a = Terminal::new(&f, &original, a.clone());
    before_a.sync(&f, &original);
    let mut before_b = Terminal::new(&f, &original, b.clone());
    before_b.sync(&f, &original);
    let artifact = f.directory.path().join("todo backup");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    let bytes = artifact_bytes(&artifact);
    let historical = todo_history(&read_snapshot(&artifact.join("database.sqlite3")));
    assert!(historical == todo_history(&f.connection()));
    assert_eq!(
        complete(
            &f,
            &original,
            &a,
            "live",
            &completed("outside-update", 3, false)
        )
        .status,
        200
    );
    assert_eq!(
        post(
            &f,
            &original,
            &a,
            &create("outside-create", "outside", "after backup")
        )
        .status,
        200
    );
    assert!(f.admin(&["device", "revoke", "B"]).status.success());
    let source_state = f.snapshot();

    let mut restored = Fixture::new();
    let target = restored.directory.path().join("restored");
    backup_ok(&restored, "restore", &artifact, Some(&target));
    restored.db = target.join("database.sqlite3");
    let mut twice = Fixture::new();
    let target2 = twice.directory.path().join("restored");
    backup_ok(&twice, "restore", &artifact, Some(&target2));
    twice.db = target2.join("database.sqlite3");
    assert!(
        restored.generation() != old_generation
            && twice.generation() != old_generation
            && restored.generation() != twice.generation()
    );
    assert!(todo_history(&restored.connection()) == historical);
    assert!(todo_history(&twice.connection()) == historical);
    assert_eq!(
        restored.count("SELECT count(*) FROM todos WHERE id='outside'"),
        0
    );
    assert_eq!(
        restored.count("SELECT completed FROM todos WHERE id='live'"),
        1
    );
    assert_eq!(
        restored.count("SELECT deleted FROM todos WHERE id='gone'"),
        1
    );
    assert_eq!(
        restored.count("SELECT baseline_sequence FROM sync_history"),
        6
    );
    let mut s = Server::start(&restored);
    let mut s2 = Server::start(&twice);
    for h in [&a, &b] {
        for (method, path, body) in [
            ("GET", "/todos", None),
            ("GET", "/todos/live", None),
            ("POST", "/todos", Some(old_create.clone())),
            ("PUT", "/todos/live/title", Some(old_conflict.clone())),
            ("GET", "/sync/changes?after=3", None),
            ("POST", "/sync/ack", Some(json!({"cursor":3}))),
        ] {
            let body = body.map(|v| v.to_string());
            assert_eq!(
                request_text_generation(
                    &restored,
                    &s.address,
                    Some(h),
                    method,
                    path,
                    body.as_deref(),
                    Some(&old_generation)
                )
                .status,
                401
            );
        }
    }
    assert_eq!(todo(&twice, &s2, &a, "GET", "/todos", None).status, 401);
    let ra = restored.add("restored-A");
    let rb = restored.add("restored-B");
    let generation = restored.generation();
    for (method, path, body) in [
        ("GET", "/todos", None),
        (
            "PUT",
            "/todos/live/title",
            Some(title("coinciding-base", 3, "old history")),
        ),
        ("POST", "/sync/ack", Some(json!({"cursor":3}))),
        ("GET", "/sync/changes?after=3", None),
    ] {
        let body = body.map(|v| v.to_string());
        let r = request_text_generation(
            &restored,
            &s.address,
            Some(&ra),
            method,
            path,
            body.as_deref(),
            Some(&old_generation),
        );
        assert_eq!(r.status, 409);
        assert_eq!(r.body["error"], "sync_generation_mismatch");
    }
    for (method, path, body) in [
        ("POST", "/todos", create("too-early", "early", "blocked")),
        (
            "PUT",
            "/todos/live/title",
            title("too-early-title", 3, "blocked"),
        ),
        (
            "PUT",
            "/todos/live/completion",
            completed("too-early-complete", 3, false),
        ),
        ("DELETE", "/todos/live", remove("too-early-delete", 3)),
    ] {
        assert_eq!(
            todo(&restored, &s, &ra, method, path, Some(&body)).body["error"],
            "baseline_required"
        );
    }
    assert_eq!(
        pull(&restored, &s, &ra, 3, 2).body["error"],
        "baseline_required"
    );
    assert_eq!(
        todo(
            &restored,
            &s,
            &ra,
            "POST",
            "/sync/ack",
            Some(&json!({"cursor":6}))
        )
        .body["error"],
        "baseline_required"
    );
    let mut ca = Terminal::new(&restored, &s, ra.clone());
    let mut cb = Terminal::new(&restored, &s, rb.clone());
    ca.sync(&restored, &s);
    cb.sync(&restored, &s);
    assert!(ca.state == cb.state && ca.state == before_a.state);
    assert_eq!(ca.item("todo", "live")["completed"], true);
    assert_eq!(ca.item("todo", "gone")["deleted"], true);
    assert_eq!(ca.item("record", "live")["version"], 1);
    assert_eq!(
        todo(&restored, &s, &ra, "GET", "/devices/me", None).body["baseline_required"],
        false
    );
    assert_eq!(
        todo(&restored, &s, &rb, "GET", "/devices/me", None).body["baseline_required"],
        false
    );

    let fresh = create("new-create", "new", "new generation");
    let success = post(&restored, &s, &ra, &fresh);
    assert_eq!(success.status, 200);
    assert!(post(&restored, &s, &ra, &fresh).body == success.body);
    cb.sync(&restored, &s);
    assert_eq!(cb.item("todo", "new")["version"], 1);
    assert_eq!(
        edit(
            &restored,
            &s,
            &rb,
            "new",
            &title("new-edit", 1, "new title")
        )
        .status,
        200
    );
    let conflict_request = completed("new-conflict", 1, true);
    let conflict = complete(&restored, &s, &ra, "new", &conflict_request);
    assert_eq!(conflict.status, 409);
    assert_eq!(conflict.body["current"]["version"], 2);
    assert_eq!(
        complete(
            &restored,
            &s,
            &rb,
            "new",
            &completed("new-complete", 2, true)
        )
        .status,
        200
    );
    ca.sync(&restored, &s);
    assert_eq!(ca.item("todo", "new")["completed"], true);
    let undo = completed("new-undo", 3, false);
    let undone = complete(&restored, &s, &ra, "new", &undo);
    assert_eq!(undone.status, 200);
    assert!(complete(&restored, &s, &ra, "new", &undo).body == undone.body);
    cb.sync(&restored, &s);
    assert_eq!(cb.item("todo", "new")["completed"], false);
    let deletion = remove("new-delete", 4);
    let deleted = drop_todo(&restored, &s, &rb, "new", &deletion);
    assert_eq!(deleted.status, 200);
    ca.sync(&restored, &s);
    cb.sync(&restored, &s);
    assert!(ca.state == cb.state);
    assert_eq!(ca.item("todo", "new")["deleted"], true);
    assert_eq!(
        post(
            &restored,
            &s,
            &ra,
            &create("cannot-revive", "gone", "blocked")
        )
        .body["error"],
        "todo_deleted"
    );
    let r = request_text_generation(
        &restored,
        &s.address,
        Some(&ra),
        "POST",
        "/todos",
        Some(&fresh.to_string()),
        Some(&old_generation),
    );
    assert_eq!(r.body["error"], "sync_generation_mismatch");
    let committed = restored.snapshot();
    let old_pid = s.pid;
    s.stop();
    let mut restarted = Server::start(&restored);
    assert_ne!(old_pid, restarted.pid);
    assert!(restored.generation() == generation);
    assert!(restored.snapshot() == committed);
    assert!(post(&restored, &restarted, &ra, &fresh).body == success.body);
    assert!(complete(&restored, &restarted, &ra, "new", &conflict_request).body == conflict.body);
    assert!(drop_todo(&restored, &restarted, &rb, "new", &deletion).body == deleted.body);
    assert_eq!(
        todo(&restored, &restarted, &ra, "GET", "/devices/me", None).body["acknowledged_cursor"],
        ca.cursor
    );
    assert_eq!(
        todo(&restored, &restarted, &rb, "GET", "/devices/me", None).body["acknowledged_cursor"],
        cb.cursor
    );
    assert_eq!(
        todo(&restored, &restarted, &ra, "GET", "/todos/new", None).status,
        404
    );
    let rebackup = restored.directory.path().join("new-history-backup");
    backup_ok(&restored, "create", &restored.db, Some(&rebackup));
    backup_ok(&restored, "check", &rebackup, None);
    assert!(f.snapshot() == source_state && artifact_bytes(&artifact) == bytes);
    restarted.stop();
    s2.stop();
    original.stop();
    for fixture in [&f, &restored, &twice] {
        assert_no_pending(fixture);
    }
    restored.assert_no_credentials_in_logs(&restarted.log, &[&ra, &rb]);
    println!(
        "PASS todo restore: mixed typed baseline, versions/completion/tombstones/receipts retained; two independent histories; old credentials/generation denied; two reauthorized terminals continue and retain success/conflict/ack across PID {old_pid} -> {}",
        restarted.pid
    );
}

#[test]
fn live_todo_backup_contains_wal_and_atomic_business_history_during_http_writes() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    assert_eq!(
        post(&f, &s, &a, &create("first", "one", "initial")).status,
        200
    );
    assert_eq!(
        post(&f, &s, &a, &create("gone", "gone", "deleted")).status,
        200
    );
    assert_eq!(
        drop_todo(&f, &s, &a, "gone", &remove("drop", 1)).status,
        200
    );
    f.connection()
        .execute(
            "INSERT INTO _storage_probe(id,value) VALUES(1,?1)",
            ["p".repeat(8 * 1024 * 1024)],
        )
        .unwrap();
    let wal = f.connection();
    assert_eq!(
        wal.query_row("PRAGMA journal_mode=WAL", [], |row| row.get::<_, String>(0))
            .unwrap(),
        "wal"
    );
    wal.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    wal.execute_batch("BEGIN; SELECT count(*) FROM todos;")
        .unwrap();
    assert_eq!(
        complete(&f, &s, &a, "one", &completed("wal-only", 1, true)).status,
        200
    );
    assert!(
        fs::metadata(PathBuf::from(format!("{}-wal", f.db.display())))
            .unwrap()
            .len()
            > 0
    );
    let raw = f.directory.path().join("ordinary-copy.sqlite3");
    fs::copy(&f.db, &raw).unwrap();
    assert_eq!(
        read_snapshot(&raw)
            .query_row("SELECT completed FROM todos WHERE id='one'", [], |row| row
                .get::<_, i64>(
                0
            ))
            .unwrap(),
        0
    );
    let artifact = f.directory.path().join("online-todo-snapshot");
    let mut child = backup_command(&f, "create", &f.db, Some(&artifact))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut writes = 0;
    let deadline = Instant::now() + Duration::from_secs(15);
    while child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "online backup timed out");
        assert_eq!(
            post(
                &f,
                &s,
                &b,
                &create(
                    &format!("during-{writes}"),
                    &format!("during-{writes}"),
                    "concurrent transaction"
                )
            )
            .status,
            200
        );
        writes += 1;
    }
    assert!(child.wait_with_output().unwrap().status.success());
    assert!(writes > 0, "no actual HTTP write overlapped backup command");
    backup_ok(&f, "check", &artifact, None);
    let snapshot = read_snapshot(&artifact.join("database.sqlite3"));
    assert_eq!(
        snapshot
            .query_row("SELECT completed FROM todos WHERE id='one'", [], |row| row
                .get::<_, i64>(
                0
            ))
            .unwrap(),
        1
    );
    assert_eq!(
        snapshot
            .query_row("SELECT deleted FROM todos WHERE id='gone'", [], |row| row
                .get::<_, i64>(
                0
            ))
            .unwrap(),
        1
    );
    assert_eq!(snapshot.query_row("SELECT count(*) FROM todos t LEFT JOIN sync_changes c ON c.todo_id=t.id AND c.version=t.version WHERE c.sequence IS NULL OR c.title IS NOT t.title OR c.completed IS NOT t.completed OR c.deleted IS NOT t.deleted",[],|row|row.get::<_,i64>(0)).unwrap(),0);
    let mut statement=snapshot.prepare("SELECT todo_id,version,deleted,title,completed,sequence,device_id FROM sync_changes WHERE entity_type='todo' ORDER BY sequence").unwrap();
    let mut rows = statement.query([]).unwrap();
    let mut events = 0;
    while let Some(row) = rows.next().unwrap() {
        let todo = json!({"id":row.get::<_,String>(0).unwrap(),"version":row.get::<_,i64>(1).unwrap(),"deleted":row.get::<_,bool>(2).unwrap(),"title":row.get::<_,Option<String>>(3).unwrap(),"completed":row.get::<_,Option<bool>>(4).unwrap()});
        let sequence: i64 = row.get(5).unwrap();
        let device: String = row.get(6).unwrap();
        let receipts:Vec<String>=snapshot.prepare("SELECT response_json FROM todo_requests WHERE device_id=?1 AND response_status=200 AND json_extract(response_json,'$.sequence')=?2").unwrap()
            .query_map((&device,sequence),|row|row.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap();
        assert_eq!(receipts.len(), 1);
        assert!(
            serde_json::from_str::<Value>(&receipts[0]).unwrap()
                == json!({"todo":todo,"sequence":sequence}),
            "snapshot transaction disagrees"
        );
        events += 1;
    }
    assert!(events >= 4);
    assert_eq!(
        edit(
            &f,
            &s,
            &a,
            "one",
            &title("after-backup", 2, "outside snapshot")
        )
        .status,
        200
    );
    assert_eq!(
        post(&f, &s, &a, &create("after", "after", "outside snapshot")).status,
        200
    );
    assert_eq!(
        snapshot
            .query_row("SELECT version FROM todos WHERE id='one'", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        2
    );
    assert_eq!(
        snapshot
            .query_row("SELECT count(*) FROM todos WHERE id='after'", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        wal.query_row("PRAGMA journal_mode", [], |row| row.get::<_, String>(0))
            .unwrap(),
        "wal"
    );
    wal.execute_batch("ROLLBACK").unwrap();
    s.stop();
    assert_no_pending(&f);
    println!(
        "PASS todo online backup: {writes} overlapping HTTP writes; {events} complete business events/receipts; WAL commit included; later changes excluded"
    );
}

fn legacy_canonical(body: &Value) -> String {
    let operation = if body["operation"]["type"] == "put" {
        format!(
            r#"{{"type":"put","content":{}}}"#,
            body["operation"]["content"]
        )
    } else {
        r#"{"type":"delete"}"#.to_owned()
    };
    format!(
        r#"{{"request_id":{},"record_id":{},"base_version":{},"operation":{}}}"#,
        body["request_id"], body["record_id"], body["base_version"], operation
    )
}

pub(super) fn seed_v4(f: &Fixture) -> PathBuf {
    seed_v2(f);
    let c = f.connection();
    c.execute_batch(include_str!("../../migrations/0003_device_sync.sql"))
        .unwrap();
    c.execute_batch(include_str!("../../migrations/0004_sync_history.sql"))
        .unwrap();
    let token = format!("phub1.legacy-A.{}", "1".repeat(64));
    let header = f.header(
        "legacy-A.header",
        &format!("Authorization: Bearer {token}\n"),
    );
    c.execute(
        "INSERT INTO devices(id,token_hash,acknowledged_cursor) VALUES('legacy-A',?1,4)",
        [Sha256::digest(token.as_bytes()).as_slice()],
    )
    .unwrap();
    c.execute(
        "INSERT INTO devices(id,token_hash,revoked) VALUES('legacy-B',?1,1)",
        [Sha256::digest(b"independent fixture").as_slice()],
    )
    .unwrap();
    c.execute_batch(
        "PRAGMA user_version=4;
        INSERT INTO sync_records VALUES('live',2,0,'version two'),('gone',2,1,NULL);",
    )
    .unwrap();
    for (key, id, version, deleted, content, body) in [
        (
            "create-live",
            "live",
            1,
            false,
            Some("version one"),
            put("create-live", "live", 0, "version one"),
        ),
        (
            "update-live",
            "live",
            2,
            false,
            Some("version two"),
            put("update-live", "live", 1, "version two"),
        ),
        (
            "create-gone",
            "gone",
            1,
            false,
            Some("gone"),
            put("create-gone", "gone", 0, "gone"),
        ),
        (
            "delete-gone",
            "gone",
            2,
            true,
            None,
            delete("delete-gone", "gone", 1),
        ),
    ] {
        c.execute("INSERT INTO sync_changes(record_id,version,deleted,content,device_id) VALUES(?1,?2,?3,?4,'legacy-A')",
            (id,version,deleted,content)).unwrap();
        let response = json!({"record":{"id":id,"version":version,"deleted":deleted,"content":content},"sequence":c.last_insert_rowid()});
        c.execute(
            "INSERT INTO sync_requests VALUES('legacy-A',?1,?2,200,?3)",
            (key, legacy_canonical(&body), response.to_string()),
        )
        .unwrap();
    }
    let conflict = json!({"error":"version_conflict","current":{"id":"live","version":2,"deleted":false,"content":"version two"}});
    c.execute(
        "INSERT INTO sync_requests VALUES('legacy-A','conflict',?1,409,?2)",
        (
            legacy_canonical(&put("conflict", "live", 1, "stale")),
            conflict.to_string(),
        ),
    )
    .unwrap();
    c.close().unwrap();
    header
}

#[test]
fn phase_four_backup_is_checked_without_mutation_and_restored_upgraded_into_new_histories() {
    let old = Fixture::new();
    let header = seed_v4(&old);
    let original_bytes = fs::read(&old.db).unwrap();
    let historical = historical_state(&old.connection());
    let generation = old.generation();
    let artifact = old.directory.path().join("format-one-schema-four");
    backup_ok(&old, "create", &old.db, Some(&artifact));
    let manifest: Value =
        serde_json::from_slice(&fs::read(artifact.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["backup_format_version"], 1);
    assert_eq!(manifest["schema_version"], 4);
    let bytes = artifact_bytes(&artifact);
    backup_ok(&old, "check", &artifact, None);
    assert!(artifact_bytes(&artifact) == bytes && fs::read(&old.db).unwrap() == original_bytes);
    let mut restored = Fixture::new();
    let target = restored.directory.path().join("upgrade-private");
    backup_ok(&restored, "restore", &artifact, Some(&target));
    restored.db = target.join("database.sqlite3");
    let mut second = Fixture::new();
    let target2 = second.directory.path().join("upgrade-private");
    backup_ok(&second, "restore", &artifact, Some(&target2));
    second.db = target2.join("database.sqlite3");
    for f in [&restored, &second] {
        assert_eq!(f.count("PRAGMA user_version"), 10);
        assert_eq!(f.count("SELECT count(*) FROM todos"), 0);
        assert_eq!(f.count("SELECT count(*) FROM todo_requests"), 0);
        assert!(historical_state(&f.connection()) == historical);
        assert_eq!(f.count("SELECT count(*) FROM devices WHERE revoked!=1 OR acknowledged_cursor!=0 OR baseline_required!=1"),0);
    }
    assert!(
        restored.generation() != generation
            && second.generation() != generation
            && restored.generation() != second.generation()
    );
    let mut s = Server::start(&restored);
    assert_eq!(
        todo(&restored, &s, &header, "GET", "/todos", None).status,
        401
    );
    let a = restored.add("new-A");
    let b = restored.add("new-B");
    let mut ca = Terminal::new(&restored, &s, a.clone());
    let mut cb = Terminal::new(&restored, &s, b.clone());
    assert_eq!(
        post(&restored, &s, &a, &create("early", "one", "blocked")).body["error"],
        "baseline_required"
    );
    ca.sync(&restored, &s);
    cb.sync(&restored, &s);
    assert!(ca.state == cb.state && ca.state.len() == 2);
    assert_eq!(ca.item("record", "gone")["deleted"], true);
    assert_eq!(
        todo(&restored, &s, &a, "GET", "/todos", None).body["todos"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        post(
            &restored,
            &s,
            &a,
            &create("first-todo", "live", "new formal todo")
        )
        .status,
        200
    );
    cb.sync(&restored, &s);
    assert_eq!(cb.item("todo", "live")["version"], 1);
    assert_eq!(cb.item("record", "live")["version"], 2);
    s.stop();
    assert!(artifact_bytes(&artifact) == bytes && fs::read(&old.db).unwrap() == original_bytes);

    // Normal v4 startup upgrades in place while keeping every old authorization,
    // revocation, generation, cursor, receipt and log. It does not invent todos.
    let mut upgraded = Server::start(&old);
    assert!(historical_state(&old.connection()) == historical);
    assert!(old.generation() == generation);
    assert_eq!(
        old.count("SELECT acknowledged_cursor FROM devices WHERE id='legacy-A'"),
        4
    );
    assert_eq!(
        old.count("SELECT revoked FROM devices WHERE id='legacy-B'"),
        1
    );
    assert_eq!(old.count("SELECT count(*) FROM todos"), 0);
    assert_eq!(
        todo(&old, &upgraded, &header, "GET", "/devices/me", None).status,
        200
    );
    let schema = old.count("PRAGMA schema_version");
    upgraded.stop();
    let mut restart = Server::start(&old);
    assert_eq!(old.count("PRAGMA schema_version"), schema);
    let replay = push(
        &old,
        &restart,
        &header,
        &put("create-live", "live", 0, "version one"),
    );
    assert_eq!(replay.status, 200);
    assert_eq!(replay.body["record"]["version"], 1);
    restart.stop();
    assert!(artifact_bytes(&artifact) == bytes);
    println!(
        "PASS legacy backup: runtime format-1/schema-4 fixture; read-only check; private restore upgrade twice; old bytes unchanged; empty todo baseline; live v4 upgrade preserves all old state"
    );
}

#[test]
fn migration_five_failure_after_rebuilding_change_log_rolls_back_entire_v4_database() {
    let f = Fixture::new();
    let _header = seed_v4(&f);
    f.connection().execute_batch("CREATE TABLE todo_requests(keep TEXT); INSERT INTO todo_requests VALUES('test-owned');").unwrap();
    let bytes = fs::read(&f.db).unwrap();
    let schema = f.rows("SELECT coalesce(sql,'') FROM sqlite_schema ORDER BY name");
    let history = historical_state(&f.connection());
    let generation = f.generation();
    let output = f.command().output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(
        log.contains("migration 0005_time_todos (version 5) failed")
            && !log.contains("HTTP server listening")
    );
    assert!(
        fs::read(&f.db).unwrap() == bytes,
        "failed migration changed original bytes"
    );
    assert!(f.rows("SELECT coalesce(sql,'') FROM sqlite_schema ORDER BY name") == schema);
    assert!(historical_state(&f.connection()) == history && f.generation() == generation);
    assert_eq!(f.count("PRAGMA user_version"), 4);
    assert_eq!(
        f.count("SELECT count(*) FROM sqlite_schema WHERE name='todos'"),
        0
    );
    // Remove only the artificial conflict inside this test's own TempDir.
    f.connection()
        .execute_batch("DROP TABLE todo_requests")
        .unwrap();
    let mut s = Server::start(&f);
    assert_eq!(f.count("PRAGMA user_version"), 10);
    s.stop();
}

pub(super) fn rehash_artifact(artifact: &Path) {
    let bytes = fs::read(artifact.join("database.sqlite3")).unwrap();
    let hash: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let path = artifact.join("manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    manifest["snapshot_bytes"] = json!(bytes.len());
    manifest["snapshot_sha256"] = json!(hash);
    fs::write(path, serde_json::to_vec(&manifest).unwrap()).unwrap();
}

#[test]
fn todo_backup_validation_rejects_missing_structure_and_business_receipt_corruption() {
    let f = Fixture::new();
    let a = f.add("A");
    let _b = f.add("B");
    let mut s = Server::start(&f);
    assert_eq!(
        post(&f, &s, &a, &create("seed", "live", "valid")).status,
        200
    );
    assert_eq!(
        complete(&f, &s, &a, "live", &completed("done", 1, true)).status,
        200
    );
    assert_eq!(
        post(&f, &s, &a, &create("gone", "gone", "valid")).status,
        200
    );
    assert_eq!(
        drop_todo(&f, &s, &a, "gone", &remove("drop", 1)).status,
        200
    );
    assert_eq!(
        edit(&f, &s, &a, "live", &title("conflict", 1, "stale")).status,
        409
    );
    let artifact = f.directory.path().join("valid");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    let state = f.snapshot();
    for (case, sql) in [
        ("missing-table", "DROP TABLE todo_requests"),
        (
            "blank-unicode",
            "UPDATE todos SET title=char(8195) WHERE id='live'",
        ),
        (
            "wrong-completion",
            "UPDATE todos SET completed=0 WHERE id='live'",
        ),
        (
            "wrong-history",
            "UPDATE sync_changes SET title='different' WHERE todo_id='live' AND version=1",
        ),
        (
            "invalid-first-state",
            "UPDATE sync_changes SET completed=1 WHERE todo_id='live' AND version=1",
        ),
        (
            "resurrected-state",
            "UPDATE todos SET deleted=0,title='revived',completed=0 WHERE id='gone'",
        ),
        (
            "missing-receipt",
            "DELETE FROM todo_requests WHERE request_id='seed'",
        ),
        (
            "duplicate-receipt",
            "INSERT INTO todo_requests SELECT device_id,'duplicate',json_set(request_json,'$.request_id','duplicate'),response_status,response_json FROM todo_requests WHERE request_id='seed'",
        ),
        (
            "bad-request",
            "UPDATE todo_requests SET request_json=json_set(request_json,'$.operation.completed',false) WHERE request_id='done'",
        ),
        (
            "bad-response",
            "UPDATE todo_requests SET response_json=json_set(response_json,'$.todo.completed',false) WHERE request_id='done'",
        ),
        (
            "wrong-device",
            "UPDATE todo_requests SET device_id='B' WHERE request_id='seed'",
        ),
        (
            "bad-conflict",
            "UPDATE todo_requests SET response_json=json_set(response_json,'$.current.completed',false) WHERE request_id='conflict'",
        ),
        (
            "wrong-sequence",
            "UPDATE sqlite_sequence SET seq=seq+1 WHERE name='sync_changes'",
        ),
        ("unknown-future", "PRAGMA user_version=99"),
        (
            "wrong-type",
            "PRAGMA ignore_check_constraints=ON; UPDATE sync_changes SET entity_type='unknown' WHERE todo_id='live'",
        ),
    ] {
        let bad = f.directory.path().join(case);
        fs::create_dir(&bad).unwrap();
        fs::set_permissions(&bad, fs::Permissions::from_mode(0o700)).unwrap();
        for name in ["database.sqlite3", "manifest.json"] {
            fs::copy(artifact.join(name), bad.join(name)).unwrap();
        }
        let connection = Connection::open(bad.join("database.sqlite3")).unwrap();
        connection.execute_batch(sql).unwrap();
        connection.close().unwrap();
        rehash_artifact(&bad);
        let before = artifact_bytes(&bad);
        let target = f.directory.path().join(format!("restore-{case}"));
        assert_eq!(
            backup_command(&f, "check", &bad, None)
                .output()
                .unwrap()
                .status
                .code(),
            Some(1),
            "accepted inconsistent todo backup"
        );
        assert_eq!(
            backup_command(&f, "restore", &bad, Some(&target))
                .output()
                .unwrap()
                .status
                .code(),
            Some(1)
        );
        assert!(
            !target.exists() && artifact_bytes(&bad) == before,
            "invalid artifact was modified or published"
        );
        assert_no_pending(&f);
    }
    assert!(f.snapshot() == state);
    s.stop();
}

#[test]
fn todo_normal_process_restart_keeps_revocations_tombstones_cached_conflicts_and_ack() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let c = f.add("C");
    let mut first = Server::start(&f);
    let initial = create("cached", "one", "normal restart");
    assert_eq!(post(&f, &first, &c, &initial).status, 200);
    assert_eq!(
        post(&f, &first, &b, &create("other", "other", "unaffected")).status,
        200
    );
    let done = completed("complete", 1, true);
    let success = complete(&f, &first, &a, "one", &done);
    assert_eq!(success.status, 200);
    let stale = title("stale", 1, "not committed");
    let conflict = edit(&f, &first, &b, "one", &stale);
    assert_eq!(conflict.status, 409);
    let deletion = remove("delete", 2);
    let deleted = drop_todo(&f, &first, &a, "one", &deletion);
    assert_eq!(deleted.status, 200);
    assert!(f.admin(&["device", "revoke", "C"]).status.success());
    let mut ca = Terminal::new(&f, &first, a.clone());
    ca.sync(&f, &first);
    let state = f.snapshot();
    let generation = f.generation();
    let pid = first.pid;
    first.stop();
    let mut second = Server::start(&f);
    assert_ne!(pid, second.pid);
    assert!(f.snapshot() == state && f.generation() == generation);
    assert_eq!(post(&f, &second, &c, &initial).status, 401);
    assert_eq!(todo(&f, &second, &c, "GET", "/todos", None).status, 401);
    assert!(complete(&f, &second, &a, "one", &done).body == success.body);
    assert!(edit(&f, &second, &b, "one", &stale).body == conflict.body);
    assert!(drop_todo(&f, &second, &a, "one", &deletion).body == deleted.body);
    assert_eq!(
        todo(&f, &second, &a, "GET", "/devices/me", None).body["acknowledged_cursor"],
        4
    );
    assert_eq!(todo(&f, &second, &a, "GET", "/todos/one", None).status, 404);
    assert_eq!(
        post(&f, &second, &b, &create("recreate", "one", "old ID")).body["error"],
        "todo_deleted"
    );
    let mut cb = Terminal::new(&f, &second, b.clone());
    cb.sync(&f, &second);
    assert!(cb.state == ca.state);
    assert_eq!(cb.item("todo", "one")["version"], 3);
    assert_eq!(cb.item("todo", "one")["deleted"], true);
    second.stop();
    f.assert_no_credentials_in_logs(&second.log, &[&a, &b, &c]);
    println!(
        "PASS todo restart: unchanged generation; revoked cache denied; tombstone, successful/conflicting receipts and cursor retained across PID {pid} -> {}",
        second.pid
    );
}
