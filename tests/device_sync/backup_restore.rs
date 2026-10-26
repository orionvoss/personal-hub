//! Phase 4 acceptance uses actual CLI/server processes, HTTP and independent SQL.
use super::*;

pub(super) fn backup_command(
    fixture: &Fixture,
    action: &str,
    source: &Path,
    target: Option<&Path>,
) -> Command {
    let mut command = fixture.command();
    command.args(["backup", action]).arg(source);
    if let Some(target) = target {
        command.arg(target);
    }
    command
}

pub(super) fn backup_ok(fixture: &Fixture, action: &str, source: &Path, target: Option<&Path>) {
    let output = backup_command(fixture, action, source, target)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "backup command failed: {action}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!fixture.directory.path().join("data").exists());
}

pub(super) fn artifact_bytes(path: &Path) -> Vec<Vec<u8>> {
    ["database.sqlite3", "manifest.json"]
        .map(|name| fs::read(path.join(name)).unwrap())
        .to_vec()
}

pub(super) fn historical_state(connection: &Connection) -> Vec<Vec<String>> {
    [
        "SELECT json_array(id,value,revision) FROM _storage_probe ORDER BY id",
        "SELECT json_array(id,version,deleted,content) FROM sync_records ORDER BY id",
        "SELECT json_array(sequence,record_id,version,deleted,content,device_id) FROM sync_changes ORDER BY sequence",
        "SELECT json_array(device_id,request_id,request_json,response_status,response_json) FROM sync_requests ORDER BY device_id,request_id",
        "SELECT json_array(name,seq) FROM sqlite_sequence ORDER BY name",
    ].iter().map(|sql| connection.prepare(sql).unwrap().query_map([], |row| row.get(0))
        .unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap()).collect()
}

fn private_state(connection: &Connection) -> Vec<String> {
    connection.prepare("SELECT json_array(id,hex(token_hash),revoked,acknowledged_cursor,baseline_required,baseline_seen_cursor) FROM devices ORDER BY id")
        .unwrap().query_map([], |row| row.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap()
}

pub(super) fn read_snapshot(path: &Path) -> Connection {
    // Generated test paths have no URI metacharacters. Immutable avoids creating side files.
    Connection::open_with_flags(
        format!("file:{}?immutable=1", path.display()),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
    )
    .unwrap()
}

pub(super) fn assert_no_pending(fixture: &Fixture) {
    assert!(
        !fs::read_dir(fixture.directory.path())
            .unwrap()
            .any(|entry| entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".personal-hub-pending-"))
    );
    assert!(!fixture.directory.path().join("data").exists());
}

fn seeded() -> (Fixture, Server, [PathBuf; 4]) {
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

fn bootstrap(fixture: &Fixture, server: &Server, header: &Path) -> HashMap<String, Value> {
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
    let mut second = Fixture::new();
    let second_destination = second.directory.path().join("second instance");
    backup_ok(&second, "restore", &artifact, Some(&second_destination));
    second.db = second_destination.join("database.sqlite3");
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
fn live_http_writes_and_uncheckpointed_wal_are_captured_as_one_committed_state() {
    let (fixture, mut server, headers) = seeded();
    fixture
        .connection()
        .execute(
            "INSERT INTO _storage_probe(id,value) VALUES(1,?1)",
            ["p".repeat(4 * 1024 * 1024)],
        )
        .unwrap();
    let wal = fixture.connection();
    let mode: String = wal
        .query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    wal.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    wal.execute_batch("BEGIN; SELECT count(*) FROM sync_changes;")
        .unwrap();
    assert_eq!(
        push(
            &fixture,
            &server,
            &headers[0],
            &put("wal-only", "wal-only", 0, "committed in WAL")
        )
        .status,
        200
    );
    let wal_path = PathBuf::from(format!("{}-wal", fixture.db.display()));
    assert!(fs::metadata(&wal_path).unwrap().len() > 0);
    let raw_copy = fixture
        .directory
        .path()
        .join("ordinary-copy-is-insufficient.sqlite3");
    fs::copy(&fixture.db, &raw_copy).unwrap();
    assert_eq!(
        read_snapshot(&raw_copy)
            .query_row(
                "SELECT count(*) FROM sync_records WHERE id='wal-only'",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
    let artifact = fixture.directory.path().join("concurrent backup");
    let mut child = backup_command(&fixture, "create", &fixture.db, Some(&artifact))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut concurrent = 0;
    let deadline = Instant::now() + Duration::from_secs(10);
    while child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "concurrent backup took too long");
        let response = push(
            &fixture,
            &server,
            &headers[1],
            &put(
                &format!("during-backup-{concurrent}"),
                "concurrent",
                concurrent,
                "atomic mutation",
            ),
        );
        assert_eq!(response.status, 200);
        concurrent += 1;
    }
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "concurrent snapshot failed");
    assert!(
        concurrent > 0,
        "no HTTP write overlapped the backup command"
    );
    backup_ok(&fixture, "check", &artifact, None);
    let snapshot = read_snapshot(&artifact.join("database.sqlite3"));
    assert_eq!(
        snapshot
            .query_row(
                "SELECT count(*) FROM sync_records WHERE id='wal-only'",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        1
    );
    assert_eq!(
        snapshot
            .query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0))
            .unwrap(),
        "ok"
    );
    assert_eq!(snapshot.query_row(
        "SELECT count(*) FROM sync_records r JOIN sync_changes c ON c.record_id=r.id AND c.version=r.version
         WHERE r.content IS NOT c.content OR r.deleted IS NOT c.deleted", [], |row| row.get::<_, i64>(0)).unwrap(), 0);
    let mut changes = snapshot.prepare("SELECT sequence,record_id,version,deleted,content,device_id FROM sync_changes ORDER BY sequence").unwrap();
    let mut rows = changes.query([]).unwrap();
    let mut change_count = 0;
    while let Some(row) = rows.next().unwrap() {
        let sequence: i64 = row.get(0).unwrap();
        let record = json!({"id": row.get::<_, String>(1).unwrap(), "version": row.get::<_, i64>(2).unwrap(),
            "deleted": row.get::<_, bool>(3).unwrap(), "content": row.get::<_, Option<String>>(4).unwrap()});
        let device: String = row.get(5).unwrap();
        let success: String = snapshot.query_row(
            "SELECT response_json FROM sync_requests WHERE device_id=?1 AND response_status=200 AND json_extract(response_json,'$.sequence')=?2",
            (&device, sequence), |row| row.get(0)).unwrap();
        assert!(
            serde_json::from_str::<Value>(&success).unwrap()
                == json!({"record": record, "sequence": sequence}),
            "transaction receipt and change snapshot differ"
        );
        change_count += 1;
    }
    assert!(change_count >= 6);
    assert_eq!(
        wal.query_row("PRAGMA journal_mode", [], |row| row.get::<_, String>(0))
            .unwrap(),
        "wal"
    );
    assert_eq!(
        push(
            &fixture,
            &server,
            &headers[0],
            &put("after-concurrent-backup", "after", 0, "service still works")
        )
        .status,
        200
    );
    assert_eq!(
        snapshot
            .query_row(
                "SELECT count(*) FROM sync_records WHERE id='after'",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
    wal.execute_batch("ROLLBACK").unwrap();
    server.stop();
    assert_no_pending(&fixture);
    println!(
        "PASS live WAL backup: {concurrent} overlapping HTTP writes; {change_count} complete changes/receipts; uncheckpointed row included; source journal mode retained"
    );
}

fn limited_command(fixture: &Fixture, action: &str, source: &Path, target: &Path) -> Command {
    let mut command = Command::new("bash");
    command
        .current_dir(fixture.directory.path())
        .env("PERSONAL_HUB_DB_PATH", &fixture.db)
        .args([
            "-c",
            "trap '' XFSZ; ulimit -f 8; exec \"$@\"",
            "backup-io-limit",
            BINARY,
            "backup",
            action,
        ])
        .arg(source)
        .arg(target);
    command
}

#[test]
fn real_io_and_lock_failures_leave_sources_targets_and_staging_in_the_expected_state() {
    let (fixture, mut server, headers) = seeded();
    let source = fs::read(&fixture.db).unwrap();
    let committed = fixture.snapshot();
    let target = fixture.directory.path().join("io-failed-backup");
    let output = limited_command(&fixture, "create", &fixture.db, &target)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("SQLite snapshot copy failed"));
    assert!(!target.exists());
    assert!(fs::read(&fixture.db).unwrap() == source);
    assert!(fixture.snapshot() == committed);
    assert_no_pending(&fixture);
    let artifact = fixture.directory.path().join("valid-backup");
    backup_ok(&fixture, "create", &fixture.db, Some(&artifact));
    let before = artifact_bytes(&artifact);
    let target = fixture.directory.path().join("io-failed-restore");
    let output = limited_command(&fixture, "restore", &artifact, &target)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("cannot copy backup snapshot into private staging")
    );
    assert!(!target.exists());
    assert!(artifact_bytes(&artifact) == before);
    assert!(fixture.snapshot() == committed);
    assert_no_pending(&fixture);
    let existing = fixture.directory.path().join("user-file");
    fs::write(&existing, b"keep existing contents").unwrap();
    assert_eq!(
        backup_command(&fixture, "restore", &artifact, Some(&existing))
            .output()
            .unwrap()
            .status
            .code(),
        Some(1)
    );
    assert!(fs::read(&existing).unwrap() == b"keep existing contents");
    let lock = fixture.connection();
    lock.execute_batch("BEGIN EXCLUSIVE").unwrap();
    let target = fixture.directory.path().join("locked-backup");
    let started = Instant::now();
    let output = backup_command(&fixture, "create", &fixture.db, Some(&target))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("cannot acquire snapshot read lock"));
    assert!(
        started.elapsed() >= Duration::from_secs(4) && started.elapsed() < Duration::from_secs(9)
    );
    assert!(!target.exists());
    assert_no_pending(&fixture);
    lock.execute_batch("ROLLBACK").unwrap();
    assert!(fs::read(&fixture.db).unwrap() == source);
    assert!(fixture.snapshot() == committed);
    assert_eq!(pull(&fixture, &server, &headers[0], 0, 100).status, 200);
    server.stop();
    println!(
        "PASS failure atomicity: real EFBIG during snapshot/copy and 5-second exclusive-lock timeout; sources unchanged; no final or pending outputs; existing target retained"
    );
}

#[test]
fn interrupted_backup_leaves_only_private_unpublished_staging() {
    let (fixture, mut server, _headers) = seeded();
    let before = fs::read(&fixture.db).unwrap();
    let lock = fixture.connection();
    lock.execute_batch("BEGIN EXCLUSIVE").unwrap();
    let target = fixture.directory.path().join("interrupted");
    let mut child = backup_command(&fixture, "create", &fixture.db, Some(&target))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    let pending = loop {
        if let Some(path) = fs::read_dir(fixture.directory.path())
            .unwrap()
            .find_map(|entry| {
                let entry = entry.unwrap();
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".personal-hub-pending-")
                    .then(|| entry.path())
            })
        {
            break path;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(5));
    };
    child.kill().unwrap();
    child.wait().unwrap();
    lock.execute_batch("ROLLBACK").unwrap();
    assert!(!target.exists());
    assert_eq!(
        fs::metadata(&pending).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        backup_command(&fixture, "check", &pending, None)
            .output()
            .unwrap()
            .status
            .code(),
        Some(1)
    );
    assert!(fs::read(&fixture.db).unwrap() == before);
    server.stop();
    // Only our own TempDir and this interrupted child's staging are removed by TempDir Drop.
    println!(
        "PASS interruption: SIGKILL before publication leaves protected pending directory; check rejects it; final absent and source unchanged"
    );
}

#[test]
fn explicit_backup_commands_never_open_default_database_even_with_invalid_environment() {
    let (fixture, mut server, _headers) = seeded();
    let artifact = fixture.directory.path().join("valid");
    backup_ok(&fixture, "create", &fixture.db, Some(&artifact));
    let mut command = backup_command(&fixture, "check", &artifact, None);
    let output = command
        .env("PERSONAL_HUB_DB_PATH", "")
        .env("PERSONAL_HUB_BIND", "invalid")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "check incorrectly parsed normal-server configuration"
    );
    for arguments in [
        vec!["backup", "check"],
        vec!["backup", "restore", "missing", "new-target"],
        vec!["backup", "create", "missing-db", "new-backup"],
        vec!["backup", "unknown"],
        vec!["backup", "restore", "valid"],
    ] {
        let output = fixture
            .command()
            .env_remove("PERSONAL_HUB_DB_PATH")
            .args(arguments)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(!fixture.directory.path().join("data").exists());
        assert!(!fixture.directory.path().join("new-target").exists());
        assert!(!fixture.directory.path().join("new-backup").exists());
        assert!(!fixture.directory.path().join("missing-db").exists());
    }
    fs::write(artifact.join("manifest.json"), b"invalid JSON").unwrap();
    let before = artifact_bytes(&artifact);
    let target = fixture.directory.path().join("bad-restore");
    let output = backup_command(&fixture, "restore", &artifact, Some(&target))
        .env_remove("PERSONAL_HUB_DB_PATH")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(!target.exists());
    assert!(artifact_bytes(&artifact) == before);
    assert_no_pending(&fixture);
    server.stop();
}

#[test]
fn restored_empty_history_requires_an_explicit_empty_pull_and_ack_before_writes() {
    let fixture = Fixture::new();
    let old = fixture.add("old");
    let artifact = fixture.directory.path().join("empty-history");
    backup_ok(&fixture, "create", &fixture.db, Some(&artifact));
    let mut restored = Fixture::new();
    let destination = restored.directory.path().join("restored");
    backup_ok(&restored, "restore", &artifact, Some(&destination));
    restored.db = destination.join("database.sqlite3");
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

#[test]
fn version_three_upgrade_retains_all_state_and_version_four_failure_rolls_back() {
    let fixture = Fixture::new();
    seed_v2(&fixture);
    let connection = fixture.connection();
    connection
        .execute_batch(include_str!("../../migrations/0003_device_sync.sql"))
        .unwrap();
    connection.execute_batch("PRAGMA user_version=3; INSERT INTO devices(id,token_hash,acknowledged_cursor) VALUES('legacy',zeroblob(32),1);
        INSERT INTO sync_records VALUES('one',1,0,'fixture');
        INSERT INTO sync_changes(record_id,version,deleted,content,device_id) VALUES('one',1,0,'fixture','legacy');").unwrap();
    connection.execute("INSERT INTO sync_requests VALUES(?1,?2,?3,200,?4)", (
        "legacy", "legacy-create", put("legacy-create", "one", 0, "fixture").to_string(),
        json!({"record":{"id":"one","version":1,"deleted":false,"content":"fixture"},"sequence":1}).to_string(),
    )).unwrap();
    let before = historical_state(&connection);
    let legacy: Vec<u8> = connection
        .query_row("SELECT token_hash FROM devices", [], |row| row.get(0))
        .unwrap();
    connection.close().unwrap();
    let mut first = Server::start(&fixture);
    assert_eq!(fixture.count("PRAGMA user_version"), 10);
    assert!(historical_state(&fixture.connection()) == before);
    assert!(
        fixture
            .connection()
            .query_row("SELECT token_hash FROM devices", [], |row| row
                .get::<_, Vec<u8>>(0))
            .unwrap()
            == legacy
    );
    assert_eq!(fixture.count("SELECT acknowledged_cursor FROM devices"), 1);
    assert_eq!(fixture.count("SELECT baseline_required FROM devices"), 0);
    let generation = fixture.generation();
    first.stop();
    let mut second = Server::start(&fixture);
    assert!(fixture.generation() == generation);
    assert!(historical_state(&fixture.connection()) == before);
    second.stop();
    let failed = Fixture::new();
    seed_v2(&failed);
    failed
        .connection()
        .execute_batch(include_str!("../../migrations/0003_device_sync.sql"))
        .unwrap();
    failed
        .connection()
        .execute_batch(
            "PRAGMA user_version=3; ALTER TABLE devices ADD COLUMN baseline_required INTEGER;",
        )
        .unwrap();
    let bytes = fs::read(&failed.db).unwrap();
    let output = failed.command().output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("migration 0004_sync_history (version 4) failed")
    );
    assert!(
        fs::read(&failed.db).unwrap() == bytes,
        "failed migration changed the v3 database"
    );
    assert_eq!(failed.count("PRAGMA user_version"), 3);
    assert_eq!(
        failed.count("SELECT count(*) FROM sqlite_schema WHERE name='sync_history'"),
        0
    );
}
