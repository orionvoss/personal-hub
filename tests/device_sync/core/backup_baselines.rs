//! Backup restoration, baseline reconstruction, and scoped-client backup contracts.
use super::*;

pub(super) fn private_state(connection: &Connection) -> Vec<String> {
    connection
        .prepare("SELECT json_array(id,hex(token_hash),revoked,acknowledged_cursor,baseline_required,baseline_seen_cursor,sync_scope,baseline_target) FROM devices ORDER BY id")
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
    assert_eq!(
        request(
            &fixture,
            &server.address,
            Some(&headers[0]),
            "POST",
            "/sync/ack",
            Some(&json!({"cursor": 5}))
        )
        .status,
        200
    );
    assert!(
        fixture
            .admin(&["device", "revoke", "revoked-before-backup"])
            .status
            .success()
    );
    fixture
        .connection()
        .execute(
            "INSERT INTO _storage_probe(id,value,revision) VALUES(?1,?2,?3)",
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
        "/devices/me",
        None,
    );
    assert_eq!(me.status, 200);
    assert_eq!(me.body["sync_generation"], fixture.generation());
    assert_eq!(me.body["acknowledged_cursor"], 0);
    assert_eq!(me.body["baseline_required"], true);
    let mut cursor = 0;
    let mut records = HashMap::new();
    loop {
        let page = pull(fixture, server, header, cursor, 2);
        assert_eq!(page.status, 200);
        for change in page.body["changes"].as_array().unwrap() {
            let record = &change["record"];
            records.insert(record["id"].as_str().unwrap().to_owned(), record.clone());
        }
        cursor = page.body["next_cursor"].as_i64().unwrap();
        assert_eq!(
            request(
                fixture,
                &server.address,
                Some(header),
                "POST",
                "/sync/ack",
                Some(&json!({"cursor": cursor}))
            )
            .status,
            200
        );
        if page.body["has_more"] == false {
            break;
        }
    }
    assert_eq!(
        request(
            fixture,
            &server.address,
            Some(header),
            "GET",
            "/devices/me",
            None
        )
        .body["baseline_required"],
        false
    );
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
    let old_cases = [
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

    assert_sync_error(
        &restored,
        &server,
        &a,
        Some(&old_generation),
        &[
            ("GET", "/sync/changes?after=3", None),
            ("POST", "/sync/ack", Some(json!({"cursor": 3}))),
            (
                "POST",
                "/sync/push",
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
    assert_sync_error(
        &restored,
        &server,
        &a,
        Some(&generation),
        &[
            (
                "POST",
                "/sync/push",
                Some(put("too-early", "new", 0, "blocked")),
            ),
            ("GET", "/sync/changes?after=3&limit=2", None),
            ("POST", "/sync/ack", Some(json!({"cursor": 5}))),
        ],
        409,
        Some("baseline_required"),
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

fn scoped_progress(c: &Connection) -> Vec<String> {
    sql_rows(
        c,
        "SELECT json_array(id,sync_scope,baseline_target,acknowledged_cursor,baseline_seen_cursor,baseline_required) FROM devices ORDER BY id",
    )
}

#[test]
fn scoped_client_backup_preserves_progress_revokes_on_restore_and_rejects_corruption() {
    let (fixture, mut server, _headers) = seeded();
    server.stop();
    let c = fixture.connection();
    for (id, scope, target, ack, seen, pending) in [
        ("scoped-time", "time", 5, 1, -1, true),
        ("scoped-finance", "finance", 5, 1, 3, true),
        ("scoped-material", "material", 5, 5, -1, false),
        ("scoped-mail", "mail", 3, 4, 5, false),
        ("scoped-vault", "vault", 0, 0, 0, false),
    ] {
        c.execute("INSERT INTO devices(id,token_hash,sync_scope,baseline_target,acknowledged_cursor,baseline_seen_cursor,baseline_required) VALUES(?1,randomblob(32),?2,?3,?4,?5,?6)", (id, scope, target, ack, seen, pending)).unwrap();
    }
    let progress = scoped_progress(&c);
    let history = historical_state(&c);
    assert!(fixture.count("SELECT count(*) FROM owner_sessions") > 0);
    c.close().unwrap();
    let artifact = fixture.directory.path().join("scoped-backup");
    backup_ok(&fixture, "create", &fixture.db, Some(&artifact));
    backup_ok(&fixture, "check", &artifact, None);
    let original = artifact_bytes(&artifact);
    let snapshot = read_snapshot(&artifact.join("database.sqlite3"));
    assert_eq!(scoped_progress(&snapshot), progress);
    assert_eq!(historical_state(&snapshot), history);
    snapshot.close().unwrap();

    let restored = restore_fixture(&artifact, "scoped-restored");
    assert_eq!(restored.count("PRAGMA user_version"), SCHEMA_VERSION);
    assert_ne!(restored.generation(), fixture.generation());
    assert_eq!(historical_state(&restored.connection()), history);
    assert_eq!(restored.count("SELECT count(*) FROM devices WHERE revoked!=1 OR acknowledged_cursor!=0 OR baseline_required!=1 OR baseline_seen_cursor!=-1"), 0);
    assert_eq!(
        restored.count("SELECT count(*) FROM owner_sessions WHERE revoked!=1"),
        0
    );
    assert_eq!(restored.count("SELECT count(*) FROM devices WHERE (sync_scope='all' AND baseline_target!=0) OR (sync_scope!='all' AND baseline_target!=5)"), 0);
    assert_eq!(
        restored.count("SELECT count(*) FROM devices WHERE sync_scope!='all'"),
        5
    );
    assert_eq!(
        restored.rows("SELECT id||':'||sync_scope FROM devices ORDER BY id"),
        fixture.rows("SELECT id||':'||sync_scope FROM devices ORDER BY id"),
    );

    assert_corruptions_rejected(
        &fixture,
        &artifact,
        &[
            (
                "unknown-scope",
                "UPDATE devices SET sync_scope='other' WHERE id='scoped-finance'",
            ),
            (
                "negative-target",
                "UPDATE devices SET baseline_target=-1 WHERE id='scoped-finance'",
            ),
            (
                "future-target",
                "UPDATE devices SET baseline_target=6 WHERE id='scoped-finance'",
            ),
            (
                "all-target",
                "UPDATE devices SET baseline_target=1 WHERE id='A'",
            ),
            (
                "ack-beyond-seen",
                "UPDATE devices SET acknowledged_cursor=4 WHERE id='scoped-finance'",
            ),
            (
                "pending-seen-beyond-target",
                "UPDATE devices SET baseline_target=2 WHERE id='scoped-finance'",
            ),
            (
                "pending-ack-beyond-target",
                "UPDATE devices SET baseline_target=1 WHERE id='scoped-finance'",
            ),
            (
                "ready-before-target",
                "UPDATE devices SET baseline_required=0 WHERE id='scoped-finance'",
            ),
            (
                "cross-scope-history",
                "UPDATE devices SET sync_scope='time',baseline_target=0,baseline_seen_cursor=-1 WHERE id='A'",
            ),
            (
                "ready-ack-beyond-seen",
                "UPDATE devices SET baseline_required=0,baseline_target=1,acknowledged_cursor=4 WHERE id='scoped-finance'",
            ),
            (
                "future-seen",
                "UPDATE devices SET baseline_seen_cursor=6 WHERE id='scoped-finance'",
            ),
        ],
    );
    assert_no_pending(&fixture);
    assert_eq!(artifact_bytes(&artifact), original);
}

#[test]
fn schema_twenty_one_backup_is_verified_before_upgrade_and_restores_as_all_scope() {
    let (fixture, mut server, _headers) = seeded();
    server.stop();
    let source = fixture.directory.path().join("schema21.sqlite3");
    schema_twenty_one_copy(&fixture, &source);
    let c = Connection::open(&source).unwrap();
    assert_eq!(
        c.query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))
            .unwrap(),
        21
    );
    assert!(c.prepare("SELECT sync_scope FROM devices").is_err());
    let history = historical_state(&c);
    c.close().unwrap();
    let bytes = fs::read(&source).unwrap();
    let artifact = fixture.directory.path().join("schema21-backup");
    backup_ok(&fixture, "create", &source, Some(&artifact));
    backup_ok(&fixture, "check", &artifact, None);
    assert_eq!(fs::read(&source).unwrap(), bytes);
    let manifest: Value =
        serde_json::from_slice(&fs::read(artifact.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["backup_format_version"], 1);
    assert_eq!(manifest["schema_version"], 21);
    let original = artifact_bytes(&artifact);
    let restored = restore_fixture(&artifact, "from-schema21");
    assert_eq!(restored.count("PRAGMA user_version"), SCHEMA_VERSION);
    assert_eq!(historical_state(&restored.connection()), history);
    assert_eq!(restored.count("SELECT count(*) FROM devices WHERE sync_scope!='all' OR baseline_target!=0 OR revoked!=1 OR acknowledged_cursor!=0 OR baseline_required!=1 OR baseline_seen_cursor!=-1"), 0);
    assert_eq!(
        restored.count("SELECT count(*) FROM owner_sessions WHERE revoked!=1"),
        0
    );
    assert_eq!(artifact_bytes(&artifact), original);
    assert_eq!(fs::read(&source).unwrap(), bytes);

    // A file claiming the old version must still match its old schema exactly.
    assert_corruptions_rejected(
        &fixture,
        &artifact,
        &[(
            "schema21-with-new-column",
            "ALTER TABLE devices ADD COLUMN sync_scope TEXT NOT NULL DEFAULT 'all'",
        )],
    );
    assert_no_pending(&fixture);
}
