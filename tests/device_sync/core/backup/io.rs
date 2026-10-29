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
