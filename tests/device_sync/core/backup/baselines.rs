use super::*;

#[test]
fn restore_rebuilds_history_authorization_and_two_terminal_baselines_across_real_restarts() {
    let (fixture, mut original, headers) = seeded();
    let old_generation = request(
        &fixture,
        &original.address,
        Some(&headers[0]),
        "GET",
        "/devices/me",
        None,
    )
    .body["sync_generation"]
        .as_str()
        .unwrap()
        .to_owned();
    let artifact = fixture.directory.path().join("full backup");
    backup_ok(&fixture, "create", &fixture.db, Some(&artifact));
    backup_ok(&fixture, "check", &artifact, None);
    let backup_bytes = artifact_bytes(&artifact);
    let snapshot = read_snapshot(&artifact.join("database.sqlite3"));
    let history = historical_state(&snapshot);
    assert!(
        history == historical_state(&fixture.connection()),
        "snapshot lost historical state"
    );
    assert!(
        private_state(&snapshot) == private_state(&fixture.connection()),
        "snapshot lost device state"
    );
    assert_eq!(
        snapshot
            .query_row(
                "SELECT revoked FROM devices WHERE id='revoked-after-backup'",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
    assert!(
        fixture
            .admin(&["device", "revoke", "revoked-after-backup"])
            .status
            .success()
    );
    assert_eq!(
        push(
            &fixture,
            &original,
            &headers[0],
            &put("post-backup-update", "live", 2, "outside snapshot")
        )
        .status,
        200
    );
    assert_eq!(
        push(
            &fixture,
            &original,
            &headers[0],
            &put(
                "post-backup-create",
                "outside-backup",
                0,
                "outside snapshot"
            )
        )
        .status,
        200
    );
    let original_state = fixture.snapshot();

    let mut restored = Fixture::new();
    let destination = restored.directory.path().join("restored instance");
    backup_ok(&restored, "restore", &artifact, Some(&destination));
    restored.db = destination.join("database.sqlite3");
    let second = restore_fixture(&artifact, "second instance");
    assert!(
        historical_state(&restored.connection()) == history,
        "restore changed historical data"
    );
    assert!(
        historical_state(&second.connection()) == history,
        "second restore changed historical data"
    );
    assert!(restored.generation() != old_generation);
    assert!(second.generation() != old_generation && second.generation() != restored.generation());
    assert_eq!(restored.count("SELECT count(*) FROM devices WHERE revoked!=1 OR acknowledged_cursor!=0 OR baseline_required!=1 OR baseline_seen_cursor!=-1"), 0);
    assert_eq!(
        restored.count("SELECT count(*) FROM sync_records WHERE id='outside-backup'"),
        0
    );
    assert_eq!(
        restored.count("SELECT baseline_sequence FROM sync_history"),
        5
    );
    assert!(
        restored.rows("SELECT restored_from_generation FROM sync_history")
            == vec![old_generation.clone()]
    );
    assert_eq!(
        fs::metadata(&destination).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        fs::metadata(&restored.db).unwrap().permissions().mode() & 0o777,
        0o600
    );

    let mut server = Server::start(&restored);
    let mut second_server = Server::start(&second);
    for header in &headers {
        for (method, path, body) in [
            ("GET", "/devices/me", None),
            ("GET", "/sync/changes?after=3", None),
            ("POST", "/sync/ack", Some(json!({"cursor": 3}))),
            (
                "POST",
                "/sync/push",
                Some(put(
                    "cached-before-revoke",
                    "revoked-owned",
                    0,
                    "non-sensitive",
                )),
            ),
        ] {
            let text = body.map(|value| value.to_string());
            let response = request_text_generation(
                &restored,
                &server.address,
                Some(header),
                method,
                path,
                text.as_deref(),
                Some(&old_generation),
            );
            assert_eq!(
                response.status, 401,
                "old credential became valid after restore"
            );
        }
    }
    assert_eq!(
        request(
            &second,
            &second_server.address,
            Some(&headers[0]),
            "GET",
            "/devices/me",
            None
        )
        .status,
        401
    );
    assert!(
        !restored
            .admin(&["device", "add", "A", "must-not-exist.header"])
            .status
            .success()
    );
    assert!(
        !restored
            .directory
            .path()
            .join("must-not-exist.header")
            .exists()
    );
    let a = restored.add("A-restored");
    let b = restored.add("B-restored");
    let generation = request(
        &restored,
        &server.address,
        Some(&a),
        "GET",
        "/devices/me",
        None,
    )
    .body["sync_generation"]
        .as_str()
        .unwrap()
        .to_owned();

    for (method, path, body) in [
        ("GET", "/sync/changes?after=3", None),
        ("POST", "/sync/ack", Some(json!({"cursor": 3}))),
        (
            "POST",
            "/sync/push",
            Some(put("old-base-coincides", "live", 2, "must not overwrite")),
        ),
    ] {
        let text = body.map(|value| value.to_string());
        let response = request_text_generation(
            &restored,
            &server.address,
            Some(&a),
            method,
            path,
            text.as_deref(),
            Some(&old_generation),
        );
        assert_eq!(response.status, 409);
        assert_eq!(response.body["error"], "sync_generation_mismatch");
    }
    for (generation, code) in [
        (None, "sync_generation_required"),
        (Some("invalid"), "invalid_sync_generation"),
    ] {
        let response = request_text_generation(
            &restored,
            &server.address,
            Some(&a),
            "GET",
            "/sync/changes?after=0",
            None,
            generation,
        );
        assert_eq!(response.status, 400);
        assert_eq!(response.body["error"], code);
    }
    let authorization = fs::read_to_string(&a).unwrap();
    let duplicate_generation = restored.header("duplicate-generation.header", &format!("{authorization}X-Personal-Hub-Generation: {generation}\nX-Personal-Hub-Generation: {generation}\n"));
    assert_eq!(
        request_text_generation(
            &restored,
            &server.address,
            Some(&duplicate_generation),
            "GET",
            "/sync/changes",
            None,
            None
        )
        .status,
        400
    );
    assert_eq!(
        push(
            &restored,
            &server,
            &a,
            &put("too-early", "new", 0, "blocked")
        )
        .body["error"],
        "baseline_required"
    );
    assert_eq!(
        pull(&restored, &server, &a, 3, 2).body["error"],
        "baseline_required"
    );
    assert_eq!(
        request(
            &restored,
            &server.address,
            Some(&a),
            "POST",
            "/sync/ack",
            Some(&json!({"cursor": 5}))
        )
        .body["error"],
        "baseline_required"
    );
    let a_records = bootstrap(&restored, &server, &a);
    let b_records = bootstrap(&restored, &server, &b);
    assert!(
        a_records == b_records && a_records.len() == 3,
        "two restored baselines differ"
    );
    assert_eq!(a_records["live"]["version"], 2);
    assert_eq!(a_records["gone"]["deleted"], true);
    assert!(a_records["live"]["content"] == "version two");

    let new_request = put("new-history-create", "new-after-restore", 0, "new fixture");
    let success = push(&restored, &server, &a, &new_request);
    assert_eq!(success.status, 200);
    assert_eq!(success.body["sequence"], 6);
    assert!(push(&restored, &server, &a, &new_request).body == success.body);
    let stale_cached = request_text_generation(
        &restored,
        &server.address,
        Some(&a),
        "POST",
        "/sync/push",
        Some(&new_request.to_string()),
        Some(&old_generation),
    );
    assert_eq!(stale_cached.body["error"], "sync_generation_mismatch");
    assert_eq!(
        push(
            &restored,
            &server,
            &b,
            &put("new-history-update", "live", 2, "new version three")
        )
        .status,
        200
    );
    let conflict_request = put("new-history-conflict", "live", 2, "stale restored client");
    let conflict = push(&restored, &server, &a, &conflict_request);
    assert_eq!(conflict.status, 409);
    assert_eq!(conflict.body["error"], "version_conflict");
    assert_eq!(
        push(
            &restored,
            &server,
            &b,
            &delete("new-history-delete", "live", 3)
        )
        .status,
        200
    );
    assert_eq!(
        push(
            &restored,
            &server,
            &a,
            &put("cannot-revive", "gone", 2, "blocked")
        )
        .body["error"],
        "record_deleted"
    );
    let changes = pull(&restored, &server, &a, 5, 100);
    assert_eq!(changes.status, 200);
    assert_eq!(changes.body["changes"].as_array().unwrap().len(), 3);
    assert_eq!(changes.body["changes"][2]["record"]["deleted"], true);
    assert_eq!(
        request(
            &restored,
            &server.address,
            Some(&b),
            "POST",
            "/sync/ack",
            Some(&json!({"cursor": 8}))
        )
        .status,
        200
    );
    let committed = restored.snapshot();
    let first_pid = server.pid;
    server.stop();
    let mut restarted = Server::start(&restored);
    assert_ne!(first_pid, restarted.pid);
    assert!(restored.generation() == generation);
    assert!(
        restored.snapshot() == committed,
        "restored sync state did not survive process restart"
    );
    assert!(push(&restored, &restarted, &a, &new_request).body == success.body);
    assert!(push(&restored, &restarted, &a, &conflict_request).body == conflict.body);
    assert_eq!(
        request(
            &restored,
            &restarted.address,
            Some(&b),
            "GET",
            "/devices/me",
            None
        )
        .body["acknowledged_cursor"],
        8
    );
    assert!(
        fixture.snapshot() == original_state,
        "restore modified the original running database"
    );
    assert_eq!(pull(&fixture, &original, &headers[0], 0, 100).status, 200);
    assert!(
        artifact_bytes(&artifact) == backup_bytes,
        "restore modified the original backup"
    );
    // Back up the restored generation as well: old receipts remain valid historical evidence.
    let rebackup = restored.directory.path().join("restored-generation-backup");
    backup_ok(&restored, "create", &restored.db, Some(&rebackup));
    backup_ok(&restored, "check", &rebackup, None);
    restarted.stop();
    second_server.stop();
    original.stop();
    restored.assert_no_credentials_in_logs(&restarted.log, &[&a, &b]);
    for fixture in [&fixture, &restored, &second] {
        assert_no_pending(fixture);
    }
    println!(
        "PASS restore: backup high=5; unique histories for two restores; old credentials/cursors/requests rejected; two baselines rebuilt; new create/update/conflict/retry/delete retained across PID {first_pid} -> {}",
        restarted.pid
    );
}

#[test]
fn restored_empty_history_requires_an_explicit_empty_pull_and_ack_before_writes() {
    let fixture = Fixture::new();
    let old = fixture.add("old");
    let artifact = fixture.directory.path().join("empty-history");
    backup_ok(&fixture, "create", &fixture.db, Some(&artifact));
    let restored = restore_fixture(&artifact, "restored");
    let mut server = Server::start(&restored);
    assert_eq!(
        request(
            &restored,
            &server.address,
            Some(&old),
            "GET",
            "/devices/me",
            None
        )
        .status,
        401
    );
    let new = restored.add("new");
    assert_eq!(
        request(
            &restored,
            &server.address,
            Some(&new),
            "POST",
            "/sync/ack",
            Some(&json!({"cursor": 0}))
        )
        .body["error"],
        "baseline_required"
    );
    assert_eq!(
        push(&restored, &server, &new, &put("early", "one", 0, "blocked")).body["error"],
        "baseline_required"
    );
    assert!(bootstrap(&restored, &server, &new).is_empty());
    assert_eq!(
        push(
            &restored,
            &server,
            &new,
            &put("ready", "one", 0, "accepted")
        )
        .status,
        200
    );
    server.stop();
}
