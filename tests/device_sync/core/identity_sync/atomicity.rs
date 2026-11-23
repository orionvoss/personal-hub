use super::*;

#[test]
fn real_failure_rollback_and_concurrent_atomic_winner() {
    let fixture = Fixture::new();
    let a = fixture.add("A");
    let b = fixture.add("B");
    let mut server = Server::start(&fixture);
    for body in [
        put("", "one", 0, "bad id"),
        put("key", "../one", 0, "bad id"),
        put("key", "one", -1, "bad version"),
        put("key", "one", 0, &"a".repeat(8193)),
        json!({"request_id": "key", "record_id": "one", "base_version": 0,
            "operation": {"type": "delete", "content": "unknown field"}}),
        json!({"request_id": "key", "record_id": "one", "base_version": 0,
            "operation": {"type": "put", "content": "ok"}, "client_timestamp": 0}),
    ] {
        assert_eq!(push(&fixture, &server, &a, &body).status, 400);
    }
    assert_eq!(
        request(
            &fixture,
            &server.address,
            Some(&a),
            "POST",
            "/sync/ack",
            Some(&json!({"cursor": 1}))
        )
        .status,
        400
    );
    assert_eq!(fixture.count("SELECT count(*) FROM sync_records"), 0);
    assert_eq!(fixture.count("SELECT count(*) FROM sync_changes"), 0);
    assert_eq!(fixture.count("SELECT count(*) FROM sync_requests"), 0);
    assert_eq!(
        push(
            &fixture,
            &server,
            &a,
            &put("seed", "existing", 0, "original")
        )
        .status,
        200
    );
    fixture
        .connection()
        .execute_batch(
            "CREATE TRIGGER acceptance_fail BEFORE INSERT ON sync_requests
         WHEN NEW.request_id LIKE 'fail-%'
         BEGIN SELECT RAISE(ABORT, 'deliberate acceptance failure after record and change'); END;",
        )
        .unwrap();
    let before = fixture.snapshot();
    let requests = [
        put("fail-create", "new", 0, "must roll back"),
        put("fail-update", "existing", 1, "must roll back"),
        delete("fail-delete", "existing", 1),
    ];
    for body in &requests {
        let response = push(&fixture, &server, &a, body);
        assert_eq!(response.status, 500);
        assert_eq!(response.body, json!({"error": "internal_error"}));
        assert_eq!(
            fixture.snapshot(),
            before,
            "actual disk rows, versions, changes, requests and sequence must roll back"
        );
    }
    fixture
        .connection()
        .execute_batch("DROP TRIGGER acceptance_fail;")
        .unwrap();
    // Failed requests left no idempotency entry; each can now succeed normally.
    assert_eq!(push(&fixture, &server, &a, &requests[0]).status, 200);
    assert_eq!(push(&fixture, &server, &a, &requests[1]).status, 200);
    let conflict = push(&fixture, &server, &a, &requests[2]);
    assert_eq!(conflict.status, 409); // The successful update advanced version to 2.
    assert_eq!(
        fixture.count("SELECT version FROM sync_records WHERE id='existing'"),
        2
    );
    assert_eq!(fixture.count("SELECT count(*) FROM sync_changes"), 3);
    assert_eq!(fixture.count("SELECT count(*) FROM sync_requests"), 4);
    let committed = fixture.snapshot();
    assert_eq!(push(&fixture, &server, &a, &requests[0]).status, 200);
    assert_eq!(push(&fixture, &server, &a, &requests[1]).status, 200);
    assert_eq!(
        push(&fixture, &server, &a, &requests[2]).body,
        conflict.body
    );
    assert_eq!(fixture.snapshot(), committed);
    let sr = fixture.count("SELECT count(*) FROM sync_records");
    let sc = fixture.count("SELECT count(*) FROM sync_changes");
    let sq = fixture.count("SELECT count(*) FROM sync_requests");
    let race_body = put("race-retry", "race-one", 0, "once");
    let (left, right) = thread::scope(|scope| {
        let left = scope.spawn(|| push(&fixture, &server, &a, &race_body));
        let right = scope.spawn(|| push(&fixture, &server, &a, &race_body));
        (left.join().unwrap(), right.join().unwrap())
    });
    assert_eq!(left.status, 200);
    assert_eq!(right.status, 200);
    assert_eq!(left.body, right.body);
    assert_eq!(fixture.count("SELECT count(*) FROM sync_records"), sr + 1);
    assert_eq!(fixture.count("SELECT count(*) FROM sync_changes"), sc + 1);
    assert_eq!(fixture.count("SELECT count(*) FROM sync_requests"), sq + 1);
    let (left, right) = thread::scope(|scope| {
        let left = scope.spawn(|| {
            push(
                &fixture,
                &server,
                &a,
                &put("race-a", "race-one", 1, "A wins"),
            )
        });
        let right = scope.spawn(|| {
            push(
                &fixture,
                &server,
                &b,
                &put("race-b", "race-one", 1, "B wins"),
            )
        });
        (left.join().unwrap(), right.join().unwrap())
    });
    assert!(
        (left.status == 200 && right.status == 409) || (left.status == 409 && right.status == 200)
    );
    let winner = if left.status == 200 { left } else { right };
    assert_eq!(
        fixture.count("SELECT version FROM sync_records WHERE id='race-one'"),
        2
    );
    assert_eq!(fixture.count("SELECT count(*) FROM sync_changes"), sc + 2);
    assert_eq!(
        fixture.rows("SELECT content FROM sync_records WHERE id='race-one'"),
        vec![winner.body["record"]["content"].as_str().unwrap()]
    );
    assert_eq!(fixture.count("SELECT count(*) FROM sync_requests"), sq + 3);
    let committed = fixture.snapshot();
    server.stop();
    let mut restarted = Server::start(&fixture);
    assert_eq!(fixture.snapshot(), committed);
    restarted.stop();
}
