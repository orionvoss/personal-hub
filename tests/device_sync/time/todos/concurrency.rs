use super::*;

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
        let state = f.snapshot();
        assert!(call(&f, &s, &a, method, path, Some(body)).body == success.body);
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
