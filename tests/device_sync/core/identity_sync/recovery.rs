use super::*;

#[test]
fn actual_new_server_process_retains_credentials_revocations_tombstones_cache_and_cursor() {
    let fixture = Fixture::new();
    let a = fixture.add("A");
    let b = fixture.add("B");
    let c = fixture.add("C");
    let mut first = Server::start(&fixture);
    let create = put("a-create", "one", 0, "created");
    let original = push(&fixture, &first, &a, &create);
    assert_eq!(original.status, 200);
    assert_eq!(
        push(&fixture, &first, &b, &put("b-update", "one", 1, "changed")).status,
        200
    );
    assert_eq!(
        push(&fixture, &first, &a, &delete("a-delete", "one", 2)).status,
        200
    );
    let revoked_request = put("c-cached", "two", 0, "retained");
    assert_eq!(push(&fixture, &first, &c, &revoked_request).status, 200);
    let conflict_request = put("b-old", "one", 1, "offline");
    let conflict = push(&fixture, &first, &b, &conflict_request);
    assert_eq!(conflict.status, 409);
    assert!(fixture.admin(&["device", "revoke", "C"]).status.success());
    assert_eq!(
        request(
            &fixture,
            &first.address,
            Some(&a),
            "POST",
            "/sync/ack",
            Some(&json!({"cursor": 4}))
        )
        .status,
        200
    );
    let before = fixture.snapshot();
    first.stop();
    let mut second = Server::start(&fixture);
    assert_ne!(first.pid, second.pid);
    assert!(
        !fs::read_to_string(&second.log)
            .unwrap()
            .contains("database migrations committed")
    );
    assert_eq!(fixture.snapshot(), before);
    let me = request(
        &fixture,
        &second.address,
        Some(&a),
        "GET",
        "/devices/me",
        None,
    );
    assert_eq!(
        me.body,
        json!({"device_id": "A", "acknowledged_cursor": 4, "sync_generation": fixture.generation(), "baseline_required": false, "sync_protocol": SYNC_PROTOCOL.parse::<i64>().unwrap()})
    );
    assert_eq!(
        request(
            &fixture,
            &second.address,
            Some(&b),
            "GET",
            "/devices/me",
            None
        )
        .status,
        200
    );
    assert_eq!(
        request(
            &fixture,
            &second.address,
            Some(&c),
            "GET",
            "/devices/me",
            None
        )
        .status,
        401
    );
    assert_eq!(pull(&fixture, &second, &c, 0, 100).status, 401);
    assert_eq!(push(&fixture, &second, &c, &revoked_request).status, 401);
    let replay = push(&fixture, &second, &a, &create);
    assert_eq!(replay.status, 200);
    assert_eq!(replay.body, original.body);
    assert_eq!(
        push(&fixture, &second, &b, &conflict_request).body,
        conflict.body
    );
    assert_eq!(
        fixture.snapshot(),
        before,
        "replayed success/conflict must not mutate state"
    );
    let changes = pull(&fixture, &second, &b, 0, 2);
    assert_eq!(changes.body["next_cursor"], 2);
    let tail = pull(&fixture, &second, &b, 2, 2);
    assert_eq!(
        tail.body["changes"][0]["record"],
        json!({"id": "one", "version": 3, "deleted": true, "content": null})
    );
    assert_eq!(tail.body["next_cursor"], 4);
    let stale = push(
        &fixture,
        &second,
        &b,
        &put(
            "new-offline-request",
            "one",
            0,
            "cannot resurrect after restart",
        ),
    );
    assert_eq!(stale.status, 409);
    assert_eq!(stale.body["error"], "record_deleted");
    assert_eq!(fixture.count("SELECT count(*) FROM sync_changes"), 4);
    second.stop();
    println!(
        "PASS cross-process sync: server PID {} -> {}; device verifiers, revocation, version=3 tombstone, 4 changes, cached success/conflict and acknowledged cursor=4 retained",
        first.pid, second.pid
    );
    fixture.assert_no_credentials_in_logs(&first.log, &[&a, &b, &c]);
    fixture.assert_no_credentials_in_logs(&second.log, &[&a, &b, &c]);
    assert!(
        !fixture.directory.path().join("data").exists(),
        "test must never use default data location"
    );
}
