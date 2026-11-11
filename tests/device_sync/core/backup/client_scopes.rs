use super::*;

fn scoped_progress(c: &Connection) -> Vec<String> {
    sql_rows(
        c,
        "SELECT json_array(id,sync_scope,baseline_target,acknowledged_cursor,baseline_seen_cursor,baseline_required) FROM devices ORDER BY id",
    )
}

#[test]
fn scoped_client_backup_preserves_progress_and_restore_revokes_all_scopes() {
    let (fixture, mut server, _headers) = seeded();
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
    assert_eq!(restored.count("PRAGMA user_version"), 22);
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
    assert_eq!(artifact_bytes(&artifact), original);
    server.stop();
}

#[test]
fn scoped_client_backup_rejects_invalid_scope_and_progress_even_when_rehashed() {
    let (fixture, mut server, _headers) = seeded();
    fixture.connection().execute("INSERT INTO devices(id,token_hash,sync_scope,baseline_target,acknowledged_cursor,baseline_seen_cursor,baseline_required) VALUES('scoped',randomblob(32),'finance',5,2,3,1)", []).unwrap();
    let artifact = fixture.directory.path().join("valid-scoped-backup");
    backup_ok(&fixture, "create", &fixture.db, Some(&artifact));
    let original = artifact_bytes(&artifact);
    for (case, sql) in [
        (
            "unknown-scope",
            "UPDATE devices SET sync_scope='other' WHERE id='scoped'",
        ),
        (
            "negative-target",
            "UPDATE devices SET baseline_target=-1 WHERE id='scoped'",
        ),
        (
            "future-target",
            "UPDATE devices SET baseline_target=6 WHERE id='scoped'",
        ),
        (
            "all-target",
            "UPDATE devices SET baseline_target=1 WHERE id='A'",
        ),
        (
            "ack-beyond-seen",
            "UPDATE devices SET acknowledged_cursor=4 WHERE id='scoped'",
        ),
        (
            "pending-seen-beyond-target",
            "UPDATE devices SET baseline_target=2 WHERE id='scoped'",
        ),
        (
            "pending-ack-beyond-target",
            "UPDATE devices SET baseline_target=1 WHERE id='scoped'",
        ),
        (
            "ready-before-target",
            "UPDATE devices SET baseline_required=0 WHERE id='scoped'",
        ),
        (
            "cross-scope-history",
            "UPDATE devices SET sync_scope='time',baseline_target=0,baseline_seen_cursor=-1 WHERE id='A'",
        ),
        (
            "ready-ack-beyond-seen",
            "UPDATE devices SET baseline_required=0,baseline_target=1,acknowledged_cursor=4 WHERE id='scoped'",
        ),
        (
            "future-seen",
            "UPDATE devices SET baseline_seen_cursor=6 WHERE id='scoped'",
        ),
    ] {
        let damaged = fixture.directory.path().join(case);
        fs::create_dir(&damaged).unwrap();
        fs::set_permissions(&damaged, fs::Permissions::from_mode(0o700)).unwrap();
        copy_artifact_files(&artifact, &damaged);
        let c = Connection::open(damaged.join("database.sqlite3")).unwrap();
        c.execute_batch("PRAGMA ignore_check_constraints=ON")
            .unwrap();
        c.execute(sql, []).unwrap();
        c.close().unwrap();
        rehash_artifact(&damaged);
        let before = artifact_bytes(&damaged);
        assert!(
            !backup_command(&fixture, "check", &damaged, None)
                .output()
                .unwrap()
                .status
                .success(),
            "accepted {case}"
        );
        let target = fixture.directory.path().join(format!("restore-{case}"));
        assert!(
            !backup_command(&fixture, "restore", &damaged, Some(&target))
                .output()
                .unwrap()
                .status
                .success(),
            "restored {case}"
        );
        assert!(!target.exists());
        assert_eq!(artifact_bytes(&damaged), before, "modified {case}");
        assert_no_pending(&fixture);
    }
    assert_eq!(artifact_bytes(&artifact), original);
    server.stop();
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
    assert_eq!(restored.count("PRAGMA user_version"), 22);
    assert_eq!(historical_state(&restored.connection()), history);
    assert_eq!(restored.count("SELECT count(*) FROM devices WHERE sync_scope!='all' OR baseline_target!=0 OR revoked!=1 OR acknowledged_cursor!=0 OR baseline_required!=1 OR baseline_seen_cursor!=-1"), 0);
    assert_eq!(
        restored.count("SELECT count(*) FROM owner_sessions WHERE revoked!=1"),
        0
    );
    assert_eq!(artifact_bytes(&artifact), original);
    assert_eq!(fs::read(&source).unwrap(), bytes);

    // A file claiming the old version must still match its old schema exactly.
    let malformed = fixture.directory.path().join("schema21-with-new-column");
    fs::create_dir(&malformed).unwrap();
    fs::set_permissions(&malformed, fs::Permissions::from_mode(0o700)).unwrap();
    copy_artifact_files(&artifact, &malformed);
    let c = Connection::open(malformed.join("database.sqlite3")).unwrap();
    c.execute_batch("ALTER TABLE devices ADD COLUMN sync_scope TEXT NOT NULL DEFAULT 'all'")
        .unwrap();
    c.close().unwrap();
    rehash_artifact(&malformed);
    assert!(
        !backup_command(&fixture, "check", &malformed, None)
            .output()
            .unwrap()
            .status
            .success()
    );
    let destination = fixture.directory.path().join("invalid-legacy-restore");
    assert!(
        !backup_command(&fixture, "restore", &malformed, Some(&destination))
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(!destination.exists());
    assert_no_pending(&fixture);
}
