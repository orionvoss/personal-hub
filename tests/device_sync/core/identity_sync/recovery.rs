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
        json!({"device_id": "A", "acknowledged_cursor": 4, "sync_generation": fixture.generation(), "baseline_required": false, "sync_protocol": 14})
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
    assert_eq!(fixture.count("PRAGMA user_version"), 21);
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
