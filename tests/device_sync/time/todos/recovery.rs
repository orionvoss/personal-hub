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

#[test]
fn todo_backup_restore_reauthorizes_two_terminals_and_keeps_new_history_across_process_restart() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut original = Server::start(&f);
    let old_create = create("original-create", "live", "at backup");
    assert_eq!(post(&f, &original, &a, &old_create).status, 200);
    assert_eq!(
        edit(
            &f,
            &original,
            &b,
            "live",
            &title("original-title", 1, "backup version")
        )
        .status,
        200
    );
    assert_eq!(
        complete(
            &f,
            &original,
            &b,
            "live",
            &completed("original-complete", 2, true)
        )
        .status,
        200
    );
    assert_eq!(
        post(
            &f,
            &original,
            &a,
            &create("gone-create", "gone", "deleted before backup")
        )
        .status,
        200
    );
    assert_eq!(
        drop_todo(&f, &original, &a, "gone", &remove("gone-delete", 1)).status,
        200
    );
    assert_eq!(
        push(
            &f,
            &original,
            &a,
            &put("original-create", "live", 0, "legacy fixture")
        )
        .status,
        200
    );
    let wal = f.connection();
    wal.pragma_update(None, "journal_mode", "WAL").unwrap();
    wal.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    wal.execute_batch("BEGIN; SELECT count(*) FROM todos")
        .unwrap();
    let old_conflict = title("original-conflict", 1, "stale");
    assert_eq!(edit(&f, &original, &a, "live", &old_conflict).status, 409);
    let old_generation = f.generation();
    let mut before_a = Terminal::new(&f, &original, a.clone());
    before_a.sync(&f, &original);
    let artifact = f.directory.path().join("todo backup");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    wal.execute_batch("ROLLBACK").unwrap();
    let bytes = artifact_bytes(&artifact);
    let historical = todo_history(&read_snapshot(&artifact.join("database.sqlite3")));
    assert!(historical == todo_history(&f.connection()));
    assert_eq!(
        complete(
            &f,
            &original,
            &a,
            "live",
            &completed("outside-update", 3, false)
        )
        .status,
        200
    );
    assert_eq!(
        post(
            &f,
            &original,
            &a,
            &create("outside-create", "outside", "after backup")
        )
        .status,
        200
    );

    let restored = restore_fixture(&artifact, "restored");
    assert_ne!(restored.generation(), old_generation);
    assert!(todo_history(&restored.connection()) == historical);
    assert_eq!(
        restored.count("SELECT count(*) FROM todos WHERE id='outside'"),
        0
    );
    assert_eq!(
        restored.count("SELECT completed FROM todos WHERE id='live'"),
        1
    );
    assert_eq!(
        restored.count("SELECT deleted FROM todos WHERE id='gone'"),
        1
    );
    assert_eq!(
        restored.count("SELECT baseline_sequence FROM sync_history"),
        6
    );
    let mut s = Server::start(&restored);
    assert_eq!(call(&restored, &s, &a, "GET", "/todos", None).status, 401);
    let ra = restored.add("restored-A");
    let rb = restored.add("restored-B");
    let generation = restored.generation();
    assert_eq!(
        request_text_generation(
            &restored,
            &s.address,
            Some(&ra),
            "GET",
            "/todos",
            None,
            Some(&old_generation)
        )
        .body["error"],
        "sync_generation_mismatch"
    );
    for (method, path, body) in [
        ("POST", "/todos", create("too-early", "early", "blocked")),
        (
            "PUT",
            "/todos/live/title",
            title("too-early-title", 3, "blocked"),
        ),
        ("DELETE", "/todos/live", remove("too-early-delete", 3)),
    ] {
        assert_eq!(
            call(&restored, &s, &ra, method, path, Some(&body)).body["error"],
            "baseline_required"
        );
    }
    let mut ca = Terminal::new(&restored, &s, ra.clone());
    let mut cb = Terminal::new(&restored, &s, rb.clone());
    ca.sync(&restored, &s);
    cb.sync(&restored, &s);
    assert!(ca.state == cb.state && ca.state == before_a.state);
    assert_eq!(ca.item("todo", "live")["completed"], true);
    assert_eq!(ca.item("todo", "gone")["deleted"], true);
    assert_eq!(ca.item("record", "live")["version"], 1);

    let fresh = create("new-create", "new", "new generation");
    let success = post(&restored, &s, &ra, &fresh);
    assert_eq!(success.status, 200);
    assert_eq!(
        edit(
            &restored,
            &s,
            &rb,
            "new",
            &title("new-edit", 1, "new title")
        )
        .status,
        200
    );
    let conflict_request = completed("new-conflict", 1, true);
    let conflict = complete(&restored, &s, &ra, "new", &conflict_request);
    assert_eq!(conflict.status, 409);
    assert_eq!(
        post(
            &restored,
            &s,
            &ra,
            &create("cannot-revive", "gone", "blocked")
        )
        .body["error"],
        "todo_deleted"
    );
    let committed = restored.snapshot();
    let old_pid = s.pid;
    s.stop();
    let mut restarted = Server::start(&restored);
    assert_ne!(old_pid, restarted.pid);
    assert!(restored.generation() == generation && restored.snapshot() == committed);
    assert!(post(&restored, &restarted, &ra, &fresh).body == success.body);
    assert!(complete(&restored, &restarted, &ra, "new", &conflict_request).body == conflict.body);
    assert!(artifact_bytes(&artifact) == bytes);
    restarted.stop();
    original.stop();
    assert_corruptions_rejected(
        &f,
        &artifact,
        &[
            ("missing-table", "DROP TABLE todo_requests"),
            (
                "blank-unicode",
                "UPDATE todos SET title=char(8195) WHERE id='live'",
            ),
            (
                "wrong-completion",
                "UPDATE todos SET completed=0 WHERE id='live'",
            ),
            (
                "wrong-history",
                "UPDATE sync_changes SET title='different' WHERE todo_id='live' AND version=1",
            ),
            (
                "resurrected-state",
                "UPDATE todos SET deleted=0,title='revived',completed=0 WHERE id='gone'",
            ),
            (
                "missing-receipt",
                "DELETE FROM todo_requests WHERE request_id='original-create'",
            ),
            (
                "bad-request",
                "UPDATE todo_requests SET request_json=json_set(request_json,'$.operation.completed',false) WHERE request_id='original-complete'",
            ),
            (
                "bad-response",
                "UPDATE todo_requests SET response_json=json_set(response_json,'$.todo.completed',false) WHERE request_id='original-complete'",
            ),
            (
                "wrong-device",
                "UPDATE todo_requests SET device_id='B' WHERE request_id='original-create'",
            ),
            (
                "bad-conflict",
                "UPDATE todo_requests SET response_json=json_set(response_json,'$.current.completed',false) WHERE request_id='original-conflict'",
            ),
            (
                "wrong-sequence",
                "UPDATE sqlite_sequence SET seq=seq+1 WHERE name='sync_changes'",
            ),
            ("unknown-future", "PRAGMA user_version=99"),
            (
                "wrong-type",
                "UPDATE sync_changes SET entity_type='unknown' WHERE todo_id='live'",
            ),
        ],
    );
    assert!(artifact_bytes(&artifact) == bytes);
    assert_no_pending(&f);
    assert_no_pending(&restored);
    restored.assert_no_credentials_in_logs(&restarted.log, &[&ra, &rb]);
}
