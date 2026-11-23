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
    assert_eq!(restored.count("PRAGMA user_version"), SCHEMA_VERSION);
    assert_eq!(restored.count("SELECT count(*) FROM todos"), 0);
    assert_eq!(restored.count("SELECT count(*) FROM todo_requests"), 0);
    assert!(historical_state(&restored.connection()) == historical);
    assert_eq!(restored.count("SELECT count(*) FROM devices WHERE revoked!=1 OR acknowledged_cursor!=0 OR baseline_required!=1"), 0);
    assert_ne!(restored.generation(), generation);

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
    // revocation, generation, cursor, receipt and log.
    let mut upgraded = Server::start(&old);
    old.reauthorize_mock(&header);
    assert_eq!(old.count("PRAGMA user_version"), SCHEMA_VERSION);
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
    let replay = push(
        &old,
        &upgraded,
        &header,
        &put("create-live", "live", 0, "version one"),
    );
    assert_eq!(replay.status, 200);
    assert_eq!(replay.body["record"]["version"], 1);
    upgraded.stop();
    assert!(artifact_bytes(&artifact) == bytes);
}
