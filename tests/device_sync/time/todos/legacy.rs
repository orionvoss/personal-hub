use super::*;

#[test]
fn phase_four_backup_is_checked_without_mutation_and_restored_upgraded_into_new_histories() {
    let old = Fixture::new();
    let header = seed_v4(&old);
    let original_bytes = fs::read(&old.db).unwrap();
    let historical = historical_state(&old.connection());
    let generation = old.generation();
    let artifact = old.directory.path().join("format-one-schema-four");
    backup_ok(&old, "create", &old.db, Some(&artifact));
    let manifest: Value =
        serde_json::from_slice(&fs::read(artifact.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["backup_format_version"], 1);
    assert_eq!(manifest["schema_version"], 4);
    let bytes = artifact_bytes(&artifact);
    backup_ok(&old, "check", &artifact, None);
    assert!(artifact_bytes(&artifact) == bytes && fs::read(&old.db).unwrap() == original_bytes);
    let restored = restore_fixture(&artifact, "upgrade-private");
    let second = restore_fixture(&artifact, "upgrade-private");
    for f in [&restored, &second] {
        assert_eq!(f.count("PRAGMA user_version"), 20);
        assert_eq!(f.count("SELECT count(*) FROM todos"), 0);
        assert_eq!(f.count("SELECT count(*) FROM todo_requests"), 0);
        assert!(historical_state(&f.connection()) == historical);
        assert_eq!(f.count("SELECT count(*) FROM devices WHERE revoked!=1 OR acknowledged_cursor!=0 OR baseline_required!=1"),0);
    }
    assert!(
        restored.generation() != generation
            && second.generation() != generation
            && restored.generation() != second.generation()
    );
    let mut s = Server::start(&restored);
    assert_eq!(
        call(&restored, &s, &header, "GET", "/todos", None).status,
        401
    );
    let a = restored.add("new-A");
    let b = restored.add("new-B");
    let mut ca = Terminal::new(&restored, &s, a.clone());
    let mut cb = Terminal::new(&restored, &s, b.clone());
    assert_eq!(
        post(&restored, &s, &a, &create("early", "one", "blocked")).body["error"],
        "baseline_required"
    );
    ca.sync(&restored, &s);
    cb.sync(&restored, &s);
    assert!(ca.state == cb.state && ca.state.len() == 2);
    assert_eq!(ca.item("record", "gone")["deleted"], true);
    assert_eq!(
        call(&restored, &s, &a, "GET", "/todos", None).body["todos"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        post(
            &restored,
            &s,
            &a,
            &create("first-todo", "live", "new formal todo")
        )
        .status,
        200
    );
    cb.sync(&restored, &s);
    assert_eq!(cb.item("todo", "live")["version"], 1);
    assert_eq!(cb.item("record", "live")["version"], 2);
    s.stop();
    assert!(artifact_bytes(&artifact) == bytes && fs::read(&old.db).unwrap() == original_bytes);

    // Normal v4 startup upgrades in place while keeping every old authorization,
    // revocation, generation, cursor, receipt and log. It does not invent todos.
    let mut upgraded = Server::start(&old);
    old.reauthorize_mock(&header);
    assert!(historical_state(&old.connection()) == historical);
    assert!(old.generation() == generation);
    assert_eq!(
        old.count("SELECT acknowledged_cursor FROM devices WHERE id='legacy-A'"),
        4
    );
    assert_eq!(
        old.count("SELECT revoked FROM devices WHERE id='legacy-B'"),
        1
    );
    assert_eq!(old.count("SELECT count(*) FROM todos"), 0);
    assert_eq!(
        call(&old, &upgraded, &header, "GET", "/devices/me", None).status,
        200
    );
    let schema = old.count("PRAGMA schema_version");
    upgraded.stop();
    let mut restart = Server::start(&old);
    assert_eq!(old.count("PRAGMA schema_version"), schema);
    let replay = push(
        &old,
        &restart,
        &header,
        &put("create-live", "live", 0, "version one"),
    );
    assert_eq!(replay.status, 200);
    assert_eq!(replay.body["record"]["version"], 1);
    restart.stop();
    assert!(artifact_bytes(&artifact) == bytes);
    println!(
        "PASS legacy backup: runtime format-1/schema-4 fixture; read-only check; private restore upgrade twice; old bytes unchanged; empty todo baseline; live v4 upgrade preserves all old state"
    );
}

#[test]
fn migration_five_failure_after_rebuilding_change_log_rolls_back_entire_v4_database() {
    let f = Fixture::new();
    let _header = seed_v4(&f);
    f.connection().execute_batch("CREATE TABLE todo_requests(keep TEXT); INSERT INTO todo_requests VALUES('test-owned');").unwrap();
    let bytes = fs::read(&f.db).unwrap();
    let schema = f.rows("SELECT coalesce(sql,'') FROM sqlite_schema ORDER BY name");
    let history = historical_state(&f.connection());
    let generation = f.generation();
    let output = f.command().output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(
        log.contains("migration 0005_time_todos (version 5) failed")
            && !log.contains("HTTP server listening")
    );
    assert!(
        fs::read(&f.db).unwrap() == bytes,
        "failed migration changed original bytes"
    );
    assert!(f.rows("SELECT coalesce(sql,'') FROM sqlite_schema ORDER BY name") == schema);
    assert!(historical_state(&f.connection()) == history && f.generation() == generation);
    assert_eq!(f.count("PRAGMA user_version"), 4);
    assert_eq!(
        f.count("SELECT count(*) FROM sqlite_schema WHERE name='todos'"),
        0
    );
    // Remove only the artificial conflict inside this test's own TempDir.
    f.connection()
        .execute_batch("DROP TABLE todo_requests")
        .unwrap();
    let mut s = Server::start(&f);
    assert_eq!(f.count("PRAGMA user_version"), 20);
    s.stop();
}
