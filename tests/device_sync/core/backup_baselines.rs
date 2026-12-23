//! Backup restoration, baseline reconstruction, and owner session backup contracts.
use super::*;

pub(super) fn private_state(connection: &Connection) -> Vec<String> {
    connection
        .prepare(
            "SELECT json_array(session_id,hex(token_hash),revoked,expires_at) FROM owner_sessions ORDER BY session_id",
        )
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

pub(super) fn seeded() -> (Fixture, Server, [PathBuf; 4]) {
    let fixture = Fixture::new();
    let headers =
        ["A", "B", "revoked-after-backup", "revoked-before-backup"].map(|id| fixture.add(id));
    let server = Server::start(&fixture);
    for (header, body) in [
        (
            &headers[2],
            put("cached-before-revoke", "revoked-owned", 0, "non-sensitive"),
        ),
        (&headers[0], put("live-create", "live", 0, "version one")),
        (&headers[1], put("live-update", "live", 1, "version two")),
        (&headers[0], put("gone-create", "gone", 0, "temporary")),
        (&headers[0], delete("gone-delete", "gone", 1)),
    ] {
        assert_eq!(push(&fixture, &server, header, &body).status, 200);
    }
    assert_eq!(
        push(
            &fixture,
            &server,
            &headers[1],
            &put("saved-conflict", "live", 1, "conflict")
        )
        .status,
        409
    );
    assert!(fixture.revoke_session("revoked-before-backup"));
    fixture
        .connection()
        .execute(
            "INSERT INTO browser_entries(id,agent,created_at,expires_at,token_hash) VALUES(?1,?2,?3,8,randomblob(32))",
            (9_007_199_254_740_993_i64, "无敏感验收记录", 7),
        )
        .unwrap();
    (fixture, server, headers)
}

pub(super) fn bootstrap(
    fixture: &Fixture,
    server: &Server,
    header: &Path,
) -> HashMap<String, Value> {
    let me = request(
        fixture,
        &server.address,
        Some(header),
        "GET",
        "/auth/context",
        None,
    );
    assert_eq!(me.status, 200);
    assert_eq!(me.body["sync_generation"], fixture.generation());
    let mut cursor = 0;
    let mut records = HashMap::new();
    loop {
        let page = pull(fixture, server, header, cursor, 2);
        assert_eq!(page.status, 200);
        for change in page.body["changes"].as_array().unwrap() {
            let record = &change["project"];
            records.insert(record["id"].as_str().unwrap().to_owned(), record.clone());
        }
        cursor = page.body["next_cursor"].as_i64().unwrap();
        if page.body["has_more"] == false {
            break;
        }
    }
    records
}

fn assert_sync_error(
    f: &Fixture,
    s: &Server,
    header: &Path,
    generation: Option<&str>,
    cases: &[(&str, &str, Option<Value>)],
    expected_status: u16,
    expected_error: Option<&str>,
) {
    for (method, path, body) in cases {
        let text = body.as_ref().map(Value::to_string);
        let response = request_text_generation(
            f,
            &s.address,
            Some(header),
            method,
            path,
            text.as_deref(),
            generation,
        );
        assert_eq!(response.status, expected_status, "{method} {path}");
        if let Some(code) = expected_error {
            assert_eq!(response.body["error"], code, "{method} {path}");
        }
    }
}

#[test]
fn restore_rebuilds_history_authorization_and_two_terminal_baselines_across_real_restarts() {
    let (fixture, mut original, headers) = seeded();
    let old_generation = request(
        &fixture,
        &original.address,
        Some(&headers[0]),
        "GET",
        "/auth/context",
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
                "SELECT revoked FROM owner_sessions WHERE receipt_namespace='revoked-after-backup'",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
    assert!(fixture.revoke_session("revoked-after-backup"));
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
    assert_eq!(
        restored.count("SELECT count(*) FROM owner_sessions WHERE revoked!=1"),
        0
    );
    assert_eq!(
        restored.count("SELECT count(*) FROM time_projects WHERE id='outside-backup'"),
        0
    );
    assert_eq!(
        restored.count("SELECT restored_through FROM database_state"),
        5
    );
    assert!(
        restored.rows("SELECT restored_from_generation FROM database_state")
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
    let old_cases = [
        ("GET", "/auth/context", None),
        ("GET", "/sync/changes?after=3", None),
        (
            "POST",
            "/projects",
            Some(put(
                "cached-before-revoke",
                "revoked-owned",
                0,
                "non-sensitive",
            )),
        ),
    ];
    for header in &headers {
        assert_sync_error(
            &restored,
            &server,
            header,
            Some(&old_generation),
            &old_cases,
            401,
            None,
        );
    }
    assert_eq!(
        request(
            &second,
            &second_server.address,
            Some(&headers[0]),
            "GET",
            "/auth/context",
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
        "/auth/context",
        None,
    )
    .body["sync_generation"]
        .as_str()
        .unwrap()
        .to_owned();

    assert_sync_error(
        &restored,
        &server,
        &a,
        Some(&old_generation),
        &[
            ("GET", "/sync/changes?after=3", None),
            (
                "POST",
                "/projects",
                Some(put("old-base-coincides", "live", 2, "must not overwrite")),
            ),
        ],
        409,
        Some("sync_generation_mismatch"),
    );
    for (generation, code) in [
        (None, "sync_generation_required"),
        (Some("invalid"), "invalid_sync_generation"),
    ] {
        assert_sync_error(
            &restored,
            &server,
            &a,
            generation,
            &[("GET", "/sync/changes?after=0", None)],
            400,
            Some(code),
        );
    }
    let authorization = fs::read_to_string(&a).unwrap();
    let duplicate_generation = restored.header(
        "duplicate-generation.header",
        &format!("{authorization}X-Personal-Hub-Generation: {generation}\nX-Personal-Hub-Generation: {generation}\n"),
    );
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
    assert_eq!(pull(&restored, &server, &a, 3, 2).status, 200);
    let a_records = bootstrap(&restored, &server, &a);
    let b_records = bootstrap(&restored, &server, &b);
    assert!(
        a_records == b_records && a_records.len() == 3,
        "two restored baselines differ"
    );
    assert_eq!(a_records["live"]["version"], 2);
    assert_eq!(a_records["gone"]["deleted"], true);
    assert!(a_records["live"]["data"]["description"] == "version two");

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
        "/projects",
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
        "project_deleted"
    );
    let changes = pull(&restored, &server, &a, 5, 100);
    assert_eq!(changes.status, 200);
    assert_eq!(changes.body["changes"].as_array().unwrap().len(), 3);
    assert_eq!(changes.body["changes"][2]["project"]["deleted"], true);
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
fn restored_empty_history_allows_direct_writes() {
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
            "/auth/context",
            None
        )
        .status,
        401
    );
    let new = restored.add("new");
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

#[test]
fn session_backup_preserves_receipts_revokes_sessions_and_rejects_corruption() {
    let (fixture, mut server, _headers) = seeded();
    server.stop();
    let c = fixture.connection();

    let progress = private_state(&c);
    let history = historical_state(&c);
    assert!(fixture.count("SELECT count(*) FROM owner_sessions") > 0);
    c.close().unwrap();
    let artifact = fixture.directory.path().join("scoped-backup");
    backup_ok(&fixture, "create", &fixture.db, Some(&artifact));
    backup_ok(&fixture, "check", &artifact, None);
    let original = artifact_bytes(&artifact);
    let snapshot = read_snapshot(&artifact.join("database.sqlite3"));
    assert_eq!(private_state(&snapshot), progress);
    assert_eq!(historical_state(&snapshot), history);
    snapshot.close().unwrap();

    let restored = restore_fixture(&artifact, "scoped-restored");
    assert_eq!(restored.count("PRAGMA user_version"), SCHEMA_VERSION);
    assert_ne!(restored.generation(), fixture.generation());
    assert_eq!(historical_state(&restored.connection()), history);
    assert_eq!(
        restored.count("SELECT count(*) FROM owner_sessions WHERE revoked!=1"),
        0
    );
    assert_eq!(
        restored.rows("SELECT session_id||':'||expires_at FROM owner_sessions ORDER BY session_id"),
        fixture.rows("SELECT session_id||':'||expires_at FROM owner_sessions ORDER BY session_id"),
    );

    assert_corruptions_rejected(
        &fixture,
        &artifact,
        &[(
            "invalid-session-expiry",
            "UPDATE owner_sessions SET expires_at=created_at WHERE session_id=(SELECT min(session_id) FROM owner_sessions)",
        )],
    );
    assert_no_pending(&fixture);
    assert_eq!(artifact_bytes(&artifact), original);
}

#[test]
fn schema_twenty_three_backup_manifest_requires_the_old_release_without_mutation() {
    let (f, mut server, _) = seeded();
    server.stop();
    let artifact = f.directory.path().join("previous-version-artifact");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    let manifest = artifact.join("manifest.json");
    let mut value: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    value["schema_version"] = json!(23);
    fs::write(&manifest, serde_json::to_vec(&value).unwrap()).unwrap();
    let bytes = artifact_bytes(&artifact);
    let destination = f.directory.path().join("must-not-restore");
    for mut command in [
        backup_command(&f, "check", &artifact, None),
        backup_command(&f, "restore", &artifact, Some(&destination)),
    ] {
        let result = command.output().unwrap();
        assert!(!result.status.success());
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("unsupported backup schema version")
        );
    }
    assert_eq!(artifact_bytes(&artifact), bytes);
    assert!(!destination.exists());
    assert_no_pending(&f);
}
