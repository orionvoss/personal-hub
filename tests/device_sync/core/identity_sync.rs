//! Owner, record sync, process replay and schema-2 contracts.
use super::*;

#[test]
fn local_owner_controls_provisioning_and_revocation_and_no_remote_enrollment_exists() {
    let fixture = Fixture::new();
    let mut server = Server::start(&fixture);
    assert_eq!(fixture.count("SELECT count(*) FROM devices"), 0);
    assert_eq!(fixture.count("SELECT count(*) FROM sync_records"), 0);
    for (method, path) in [
        ("GET", "/devices/me"),
        ("GET", "/sync/changes"),
        ("POST", "/sync/push"),
        ("POST", "/sync/ack"),
    ] {
        assert_eq!(
            request(&fixture, &server.address, None, method, path, None).status,
            401
        );
    }
    for path in ["/devices", "/devices/register", "/owner", "/init"] {
        assert_eq!(
            request(
                &fixture,
                &server.address,
                None,
                "POST",
                path,
                Some(&json!({}))
            )
            .status,
            404
        );
    }
    let a = fixture.add("A");
    let b = fixture.add("B");
    let me = request(
        &fixture,
        &server.address,
        Some(&a),
        "GET",
        "/devices/me",
        None,
    );
    assert_eq!(me.status, 200);
    assert_eq!(
        me.body,
        json!({"device_id": "A", "acknowledged_cursor": 0, "sync_generation": fixture.generation(), "baseline_required": false, "sync_protocol": 10})
    );
    assert!(
        fs::read(&a).unwrap() != fs::read(&b).unwrap(),
        "credentials must be independent"
    );

    let existing = fixture.directory.path().join("duplicate.header");
    assert!(
        !fixture
            .command()
            .args(["device", "add", "A"])
            .arg(&existing)
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(!existing.exists());
    let before = fs::read(&a).unwrap();
    assert!(
        !fixture
            .command()
            .args(["device", "add", "C"])
            .arg(&a)
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(
        fs::read(&a).unwrap() == before,
        "existing credential file must not be overwritten"
    );
    let link = fixture.directory.path().join("link.header");
    symlink(&a, &link).unwrap();
    assert!(
        !fixture
            .command()
            .args(["device", "add", "C"])
            .arg(&link)
            .output()
            .unwrap()
            .status
            .success()
    );
    assert_eq!(fixture.count("SELECT count(*) FROM devices"), 2);

    let header = fs::read_to_string(&a).unwrap();
    let forged = fixture.header("forged.header", &header.replace(".A.", ".B."));
    let wrong = fixture.header(
        "wrong.header",
        &format!("Authorization: Bearer phub1.A.{}\n", "0".repeat(64)),
    );
    let duplicate = fixture.header("two.header", &format!("{header}{header}"));
    let basic = fixture.header("basic.header", &header.replace("Bearer ", "Basic "));
    for invalid in [&forged, &wrong, &duplicate, &basic] {
        assert_eq!(
            request(
                &fixture,
                &server.address,
                Some(invalid),
                "GET",
                "/devices/me",
                None
            )
            .status,
            401
        );
    }
    let mut forged_body = put("forged", "one", 0, "test");
    forged_body["device_id"] = json!("B");
    assert_eq!(push(&fixture, &server, &a, &forged_body).status, 400);
    assert_eq!(fixture.count("SELECT count(*) FROM sync_records"), 0);
    let cached = put("cached", "one", 0, "test");
    assert_eq!(push(&fixture, &server, &a, &cached).status, 200);
    let snapshot = fixture.snapshot();
    assert!(fixture.admin(&["device", "revoke", "A"]).status.success());
    assert!(fixture.admin(&["device", "revoke", "A"]).status.success());
    assert!(
        !fixture
            .admin(&["device", "revoke", "unknown"])
            .status
            .success()
    );
    for (method, path, body) in [
        ("GET", "/devices/me", None),
        ("GET", "/sync/changes", None),
        ("POST", "/sync/push", Some(&cached)),
        ("POST", "/sync/ack", Some(&json!({"cursor": 1}))),
    ] {
        assert_eq!(
            request(&fixture, &server.address, Some(&a), method, path, body).status,
            401
        );
    }
    assert_eq!(&fixture.snapshot()[..3], &snapshot[..3]);
    assert_eq!(
        request(
            &fixture,
            &server.address,
            Some(&b),
            "GET",
            "/devices/me",
            None
        )
        .status,
        200
    );
    server.stop();
    fixture.assert_no_credentials_in_logs(&server.log, &[&a, &b]);
}

#[test]
fn two_terminals_sync_exact_content_conflicts_idempotency_and_tombstones() {
    let fixture = Fixture::new();
    let a = fixture.add("A");
    let b = fixture.add("B");
    let mut server = Server::start(&fixture);
    let text = "无敏感信息 'quotes'\n准确内容";
    let create = put("same-key", "one", 0, text);
    let created = push(&fixture, &server, &a, &create);
    assert_eq!(created.status, 200);
    assert_eq!(
        created.body,
        json!({"record": {"id": "one", "version": 1, "deleted": false, "content": text}, "sequence": 1})
    );
    let received = pull(&fixture, &server, &b, 0, 100);
    assert_eq!(received.status, 200);
    assert_eq!(
        received.body["changes"][0]["record"],
        created.body["record"]
    );
    assert_eq!(received.body["changes"][0]["device_id"], "A");
    assert_eq!(
        push(
            &fixture,
            &server,
            &b,
            &put("b-change", "one", 1, "B version 2")
        )
        .status,
        200
    );
    let received = pull(&fixture, &server, &a, 1, 100);
    assert_eq!(received.body["changes"][0]["record"]["version"], 2);
    assert_eq!(
        received.body["changes"][0]["record"]["content"],
        "B version 2"
    );

    let winner = push(
        &fixture,
        &server,
        &a,
        &put("a-wins", "one", 2, "A version 3"),
    );
    assert_eq!(winner.status, 200);
    let losing_request = put("b-conflict", "one", 2, "must not overwrite");
    let conflict = push(&fixture, &server, &b, &losing_request);
    assert_eq!(conflict.status, 409);
    assert_eq!(conflict.body["error"], "version_conflict");
    assert_eq!(conflict.body["current"]["version"], 3);
    assert_eq!(
        fixture.count("SELECT version FROM sync_records WHERE id='one'"),
        3
    );
    assert_eq!(fixture.count("SELECT count(*) FROM sync_changes"), 3);
    assert_eq!(
        fixture.rows("SELECT content FROM sync_records WHERE id='one'"),
        vec!["A version 3"]
    );

    let before = fixture.snapshot();
    let replay = push(&fixture, &server, &a, &create);
    assert_eq!(replay.status, 200);
    assert_eq!(replay.body, created.body);
    let reordered = format!(
        "  {{\"operation\":{{\"content\":{},\"type\":\"put\"}},\"base_version\":0,\"record_id\":\"one\",\"request_id\":\"same-key\"}}  ",
        json!(text)
    );
    let reordered = request_text(
        &fixture,
        &server.address,
        Some(&a),
        "POST",
        "/sync/push",
        Some(&reordered),
    );
    assert_eq!(reordered.status, 200);
    assert_eq!(reordered.body, created.body);
    assert_eq!(fixture.snapshot(), before);
    assert_eq!(
        push(
            &fixture,
            &server,
            &a,
            &put("same-key", "one", 0, "different")
        )
        .status,
        409
    );
    assert_eq!(fixture.snapshot(), before);
    // Same key is independent for B and creates a separate, unaffected record.
    assert_eq!(
        push(
            &fixture,
            &server,
            &b,
            &put("same-key", "two", 0, "independent")
        )
        .status,
        200
    );
    let removed = push(&fixture, &server, &a, &delete("delete-one", "one", 3));
    assert_eq!(removed.status, 200);
    assert_eq!(
        removed.body["record"],
        json!({"id": "one", "version": 4, "deleted": true, "content": null})
    );
    let received = pull(&fixture, &server, &b, 4, 100);
    assert_eq!(
        received.body["changes"][0]["record"],
        removed.body["record"]
    );
    let replayed_conflict = push(&fixture, &server, &b, &losing_request);
    assert_eq!(replayed_conflict.status, 409);
    assert_eq!(
        replayed_conflict.body, conflict.body,
        "conflict result is durably idempotent"
    );
    for (key, version) in [
        ("offline-old", 2),
        ("create-again", 0),
        ("restore-current", 4),
    ] {
        let response = push(
            &fixture,
            &server,
            &b,
            &put(key, "one", version, "cannot revive"),
        );
        assert_eq!(response.status, 409);
        assert_eq!(response.body["error"], "record_deleted");
        assert_eq!(response.body["current"]["version"], 4);
    }
    assert_eq!(
        fixture.count("SELECT version FROM sync_records WHERE id='one'"),
        4
    );
    assert_eq!(
        fixture.count("SELECT deleted FROM sync_records WHERE id='one'"),
        1
    );
    assert_eq!(
        fixture.count("SELECT count(*) FROM sync_changes WHERE record_id='one'"),
        4
    );
    assert_eq!(
        fixture.rows("SELECT content FROM sync_records WHERE id='two'"),
        vec!["independent"]
    );
    assert_eq!(fixture.count("SELECT count(*) FROM sync_changes"), 5);
    assert_eq!(
        push(
            &fixture,
            &server,
            &a,
            &delete("missing-delete", "missing", 0)
        )
        .status,
        409
    );
    assert_eq!(
        push(
            &fixture,
            &server,
            &a,
            &put("missing-base", "missing", 3, "absent")
        )
        .status,
        409
    );
    assert_eq!(fixture.count("SELECT count(*) FROM sync_records"), 2);
    server.stop();
}
#[test]
fn pagination_boundaries_acknowledgements_and_client_clock_independence() {
    let fixture = Fixture::new();
    let a = fixture.add("A");
    let b = fixture.add("B");
    let mut server = Server::start(&fixture);
    let empty = pull(&fixture, &server, &b, 0, 2);
    assert_eq!(
        empty.body,
        json!({"changes": [], "next_cursor": 0, "has_more": false, "high_watermark": 0})
    );
    for index in 1..=6 {
        assert_eq!(
            push(
                &fixture,
                &server,
                &a,
                &put(
                    &format!("req-{index}"),
                    &format!("row-{index}"),
                    0,
                    "fixture"
                )
            )
            .status,
            200
        );
    }
    let first = pull(&fixture, &server, &b, 0, 2);
    assert_eq!(first.body["next_cursor"], 2);
    assert_eq!(first.body["high_watermark"], 6);
    assert_eq!(first.body["has_more"], true);
    let mut sequences = vec![1, 2];
    // A new commit between pages is still returned in order, without offset skipping.
    assert_eq!(
        push(
            &fixture,
            &server,
            &a,
            &put("req-7", "row-7", 0, "new during paging")
        )
        .status,
        200
    );
    let mut after = 2;
    loop {
        let page = pull(&fixture, &server, &b, after, 2);
        assert_eq!(page.status, 200);
        for change in page.body["changes"].as_array().unwrap() {
            sequences.push(change["sequence"].as_i64().unwrap());
        }
        after = page.body["next_cursor"].as_i64().unwrap();
        if !page.body["has_more"].as_bool().unwrap() {
            break;
        }
    }
    assert_eq!(sequences, (1..=7).collect::<Vec<_>>());
    assert_eq!(after, 7);
    let empty = pull(&fixture, &server, &b, 7, 2);
    assert_eq!(
        empty.body,
        json!({"changes": [], "next_cursor": 7, "has_more": false, "high_watermark": 7})
    );
    // Exactly one full page at the boundary must not advertise another page.
    assert_eq!(pull(&fixture, &server, &b, 5, 2).body["has_more"], false);
    assert_eq!(
        request(
            &fixture,
            &server.address,
            Some(&b),
            "GET",
            "/devices/me",
            None
        )
        .body["acknowledged_cursor"],
        0
    );
    for _ in 0..2 {
        assert_eq!(
            request(
                &fixture,
                &server.address,
                Some(&b),
                "POST",
                "/sync/ack",
                Some(&json!({"cursor": 7}))
            )
            .status,
            200
        );
    }
    assert_eq!(
        request(
            &fixture,
            &server.address,
            Some(&b),
            "POST",
            "/sync/ack",
            Some(&json!({"cursor": 6}))
        )
        .status,
        409
    );
    for cursor in [-1, 8] {
        assert_eq!(
            request(
                &fixture,
                &server.address,
                Some(&b),
                "POST",
                "/sync/ack",
                Some(&json!({"cursor": cursor}))
            )
            .status,
            400
        );
    }
    for query in [
        "after=-1",
        "after=8",
        "after=x",
        "after=9223372036854775808",
        "after=0&limit=0",
        "limit=201",
        "limit=x",
        "device_id=A",
        "after=0&after=1",
    ] {
        assert_eq!(
            request(
                &fixture,
                &server.address,
                Some(&b),
                "GET",
                &format!("/sync/changes?{query}"),
                None
            )
            .status,
            400
        );
    }
    assert_eq!(
        fixture.count("SELECT acknowledged_cursor FROM devices WHERE id='B'"),
        7
    );
    assert_eq!(
        fixture.count("SELECT acknowledged_cursor FROM devices WHERE id='A'"),
        0
    );
    let pid = server.pid;
    server.stop();
    let mut restarted = Server::start(&fixture);
    assert_ne!(pid, restarted.pid);
    assert_eq!(
        request(
            &fixture,
            &restarted.address,
            Some(&b),
            "GET",
            "/devices/me",
            None
        )
        .body["acknowledged_cursor"],
        7
    );
    assert_eq!(
        pull(&fixture, &restarted, &b, 7, 2).body["changes"],
        json!([])
    );
    restarted.stop();
}

#[test]
fn real_failure_after_record_and_change_writes_rolls_back_every_table_and_can_retry() {
    let fixture = Fixture::new();
    let a = fixture.add("A");
    let mut server = Server::start(&fixture);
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
    server.stop();
    let mut restarted = Server::start(&fixture);
    assert_eq!(fixture.snapshot(), committed);
    restarted.stop();
}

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
        json!({"device_id": "A", "acknowledged_cursor": 4, "sync_generation": fixture.generation(), "baseline_required": false, "sync_protocol": 10})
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

#[test]
fn version_two_upgrade_and_mid_migration_failure_are_checked_in_real_processes() {
    let fixture = Fixture::new();
    seed_v2(&fixture);
    let mut first = Server::start(&fixture);
    assert_eq!(fixture.count("PRAGMA user_version"), 16);
    assert_eq!(
        fixture.rows("SELECT json_array(id, value, revision) FROM _storage_probe"),
        vec!["[17,\"old fixture\",7]"]
    );
    assert_eq!(fixture.count("SELECT count(*) FROM devices"), 0);
    let schema_version = fixture.count("PRAGMA schema_version");
    first.stop();
    let mut second = Server::start(&fixture);
    assert_eq!(fixture.count("PRAGMA schema_version"), schema_version);
    second.stop();

    let failed = Fixture::new();
    seed_v2(&failed);
    failed
        .connection()
        .execute_batch(
            "CREATE TABLE sync_changes (legacy TEXT); INSERT INTO sync_changes VALUES ('keep');",
        )
        .unwrap();
    let schema = failed.rows("SELECT sql FROM sqlite_schema ORDER BY name");
    let bytes = fs::read(&failed.db).unwrap();
    let output = Command::new("timeout")
        .arg("8")
        .arg(BINARY)
        .current_dir(failed.directory.path())
        .env("PERSONAL_HUB_DB_PATH", &failed.db)
        .env("PERSONAL_HUB_BIND", "127.0.0.1:0")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(log.contains("migration 0003_device_sync (version 3) failed"));
    assert!(!log.contains("HTTP server listening"));
    assert_eq!(failed.count("PRAGMA user_version"), 2);
    assert_eq!(
        failed.rows("SELECT sql FROM sqlite_schema ORDER BY name"),
        schema
    );
    assert_eq!(
        failed.rows("SELECT json_array(id, value, revision) FROM _storage_probe"),
        vec!["[17,\"old fixture\",7]"]
    );
    assert_eq!(failed.rows("SELECT legacy FROM sync_changes"), vec!["keep"]);
    assert!(
        fs::read(&failed.db).unwrap() == bytes,
        "failed startup must preserve the original database bytes"
    );
}

#[test]
fn concurrent_retries_and_competing_versions_have_one_atomic_winner() {
    let fixture = Fixture::new();
    let a = fixture.add("A");
    let b = fixture.add("B");
    let mut server = Server::start(&fixture);
    let body = put("retry", "one", 0, "once");
    let (left, right) = thread::scope(|scope| {
        let left = scope.spawn(|| push(&fixture, &server, &a, &body));
        let right = scope.spawn(|| push(&fixture, &server, &a, &body));
        (left.join().unwrap(), right.join().unwrap())
    });
    assert_eq!(left.status, 200);
    assert_eq!(right.status, 200);
    assert_eq!(left.body, right.body);
    assert_eq!(fixture.count("SELECT count(*) FROM sync_records"), 1);
    assert_eq!(fixture.count("SELECT count(*) FROM sync_changes"), 1);
    assert_eq!(fixture.count("SELECT count(*) FROM sync_requests"), 1);
    let (left, right) = thread::scope(|scope| {
        let left = scope.spawn(|| push(&fixture, &server, &a, &put("race-a", "one", 1, "A wins")));
        let right = scope.spawn(|| push(&fixture, &server, &b, &put("race-b", "one", 1, "B wins")));
        (left.join().unwrap(), right.join().unwrap())
    });
    assert!(
        (left.status == 200 && right.status == 409) || (left.status == 409 && right.status == 200)
    );
    let winner = if left.status == 200 { left } else { right };
    assert_eq!(
        fixture.count("SELECT version FROM sync_records WHERE id='one'"),
        2
    );
    assert_eq!(fixture.count("SELECT count(*) FROM sync_changes"), 2);
    assert_eq!(
        fixture.rows("SELECT content FROM sync_records WHERE id='one'"),
        vec![winner.body["record"]["content"].as_str().unwrap()]
    );
    assert_eq!(fixture.count("SELECT count(*) FROM sync_requests"), 3);
    server.stop();
}

#[test]
fn invalid_mutations_and_acknowledgements_never_write_partial_state() {
    let fixture = Fixture::new();
    let a = fixture.add("A");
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
    assert_eq!(fixture.count("SELECT count(*) FROM sync_records"), 0);
    assert_eq!(fixture.count("SELECT count(*) FROM sync_changes"), 0);
    assert_eq!(fixture.count("SELECT count(*) FROM sync_requests"), 0);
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
    server.stop();
}
