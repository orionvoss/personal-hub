//! Backup I/O limits, lock failures, interruption staging and concurrent WAL snapshots.
use super::backup_baselines::seeded;
use super::*;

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
fn real_io_lock_interruption_and_invalid_cli_environment_leave_sources_and_staging_intact() {
    let (fixture, mut server, headers) = seeded();
    let source = fs::read(&fixture.db).unwrap();
    let committed = fixture.snapshot();
    let target = fixture.directory.path().join("io-failed-backup");
    let output = limited_command(&fixture, "create", &fixture.db, &target)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(log.contains("SQLite snapshot copy failed"));
    assert!(log.contains("component=\"backup\"") && log.contains("operation=\"create\""));
    assert!(!log.contains("io-failed-backup"));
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

    // WAL writers do not block snapshot readers. Use a standalone rollback-mode
    // snapshot to exercise a real exclusive read lock and interruption.
    let locked = artifact.join("database.sqlite3");
    let lock = rusqlite::Connection::open(&locked).unwrap();
    lock.execute_batch("BEGIN EXCLUSIVE").unwrap();
    let target = fixture.directory.path().join("locked-backup");
    let started = Instant::now();
    let output = backup_command(&fixture, "create", &locked, Some(&target))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("cannot acquire snapshot read lock"));
    assert!(
        started.elapsed() >= Duration::from_secs(4) && started.elapsed() < Duration::from_secs(9)
    );
    assert!(!target.exists());
    assert_no_pending(&fixture);

    // Interruption (SIGKILL) while blocked on the exclusive lock leaves private unpublished staging.
    let interrupted_target = fixture.directory.path().join("interrupted");
    let mut child = backup_command(&fixture, "create", &locked, Some(&interrupted_target))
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
    assert!(!interrupted_target.exists());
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
    assert!(fs::read(&fixture.db).unwrap() == source);
    assert!(fixture.snapshot() == committed);
    assert_eq!(pull(&fixture, &server, &headers[0], 0, 100).status, 200);
    server.stop();

    // Explicit backup commands ignore invalid server env and never touch default data/.
    let check_ok = backup_command(&fixture, "check", &artifact, None)
        .env("PERSONAL_HUB_DB_PATH", "")
        .env("PERSONAL_HUB_BIND", "invalid")
        .output()
        .unwrap();
    assert!(
        check_ok.status.success(),
        "check incorrectly parsed normal-server configuration"
    );
    for arguments in [
        vec!["backup", "check"],
        vec!["backup", "restore", "missing", "new-target"],
        vec!["backup", "create", "missing-db", "new-backup"],
        vec!["backup", "unknown"],
        vec!["backup", "restore", "valid-backup"],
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
    let bad_target = fixture.directory.path().join("bad-restore");
    let output = backup_command(&fixture, "restore", &artifact, Some(&bad_target))
        .env_remove("PERSONAL_HUB_DB_PATH")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(!bad_target.exists());
    assert!(artifact_bytes(&artifact) != before);
    fs::remove_dir_all(&pending).unwrap();
    assert_no_pending(&fixture);
}

#[test]
fn live_http_writes_and_uncheckpointed_wal_are_captured_as_one_committed_state() {
    let (fixture, mut server, headers) = seeded();
    fixture
        .connection()
        .execute(
            "INSERT INTO browser_entries(token_hash,created_at,expires_at,agent) VALUES(randomblob(32),1,2,?1)",
            ["p".repeat(4 * 1024 * 1024)],
        )
        .unwrap();
    let wal = fixture.connection();
    let mode: String = wal
        .query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    wal.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    wal.execute_batch("BEGIN; SELECT count(*) FROM object_changes;")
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
                "SELECT count(*) FROM time_projects WHERE id='wal-only'",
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
    fixture
        .connection()
        .execute(
            "UPDATE owner_sessions SET last_seen=last_seen-600,created_at=created_at-600",
            [],
        )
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
        assert_eq!(pull(&fixture, &server, &headers[0], 0, 1).status, 200);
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
                "SELECT count(*) FROM time_projects WHERE id='wal-only'",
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
    assert_eq!(
        snapshot
            .query_row(
                "SELECT count(*) FROM time_projects r JOIN object_changes c ON c.project_id=r.id AND c.version=r.version
                 WHERE r.data IS NOT c.project_data OR r.deleted IS NOT c.deleted",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
    let mut changes = snapshot
        .prepare("SELECT sequence,project_id,version,deleted,project_data,receipt_namespace FROM object_changes ORDER BY sequence")
        .unwrap();
    let mut rows = changes.query([]).unwrap();
    let mut change_count = 0;
    while let Some(row) = rows.next().unwrap() {
        let sequence: i64 = row.get(0).unwrap();
        let record = json!({"id": row.get::<_, String>(1).unwrap(), "version": row.get::<_, i64>(2).unwrap(),
            "deleted": row.get::<_, bool>(3).unwrap(), "data": row.get::<_, Option<String>>(4).unwrap().map(|v|serde_json::from_str::<Value>(&v).unwrap())});
        let device: String = row.get(5).unwrap();
        let success: String = snapshot
            .query_row(
                "SELECT response_json FROM project_requests WHERE receipt_namespace=?1 AND response_status=200 AND json_extract(response_json,'$.sequence')=?2",
                (&device, sequence),
                |row| row.get(0),
            )
            .unwrap();
        assert!(
            serde_json::from_str::<Value>(&success).unwrap()
                == json!({"project": record, "sequence": sequence}),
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
                "SELECT count(*) FROM time_projects WHERE id='after'",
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
