use super::*;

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
    // Identical raw IDs must survive as distinct types in the restored baseline.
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
    let old_conflict = title("original-conflict", 1, "stale");
    assert_eq!(edit(&f, &original, &a, "live", &old_conflict).status, 409);
    let old_generation = f.generation();
    let mut before_a = Terminal::new(&f, &original, a.clone());
    before_a.sync(&f, &original);
    let mut before_b = Terminal::new(&f, &original, b.clone());
    before_b.sync(&f, &original);
    let artifact = f.directory.path().join("todo backup");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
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
    assert!(f.admin(&["device", "revoke", "B"]).status.success());
    let source_state = f.snapshot();

    let restored = restore_fixture(&artifact, "restored");
    let twice = restore_fixture(&artifact, "restored");
    assert!(
        restored.generation() != old_generation
            && twice.generation() != old_generation
            && restored.generation() != twice.generation()
    );
    assert!(todo_history(&restored.connection()) == historical);
    assert!(todo_history(&twice.connection()) == historical);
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
    let mut s2 = Server::start(&twice);
    for h in [&a, &b] {
        for (method, path, body) in [
            ("GET", "/todos", None),
            ("GET", "/todos/live", None),
            ("POST", "/todos", Some(old_create.clone())),
            ("PUT", "/todos/live/title", Some(old_conflict.clone())),
            ("GET", "/sync/changes?after=3", None),
            ("POST", "/sync/ack", Some(json!({"cursor":3}))),
        ] {
            let body = body.map(|v| v.to_string());
            assert_eq!(
                request_text_generation(
                    &restored,
                    &s.address,
                    Some(h),
                    method,
                    path,
                    body.as_deref(),
                    Some(&old_generation)
                )
                .status,
                401
            );
        }
    }
    assert_eq!(call(&twice, &s2, &a, "GET", "/todos", None).status, 401);
    let ra = restored.add("restored-A");
    let rb = restored.add("restored-B");
    let generation = restored.generation();
    for (method, path, body) in [
        ("GET", "/todos", None),
        (
            "PUT",
            "/todos/live/title",
            Some(title("coinciding-base", 3, "old history")),
        ),
        ("POST", "/sync/ack", Some(json!({"cursor":3}))),
        ("GET", "/sync/changes?after=3", None),
    ] {
        let body = body.map(|v| v.to_string());
        let r = request_text_generation(
            &restored,
            &s.address,
            Some(&ra),
            method,
            path,
            body.as_deref(),
            Some(&old_generation),
        );
        assert_eq!(r.status, 409);
        assert_eq!(r.body["error"], "sync_generation_mismatch");
    }
    for (method, path, body) in [
        ("POST", "/todos", create("too-early", "early", "blocked")),
        (
            "PUT",
            "/todos/live/title",
            title("too-early-title", 3, "blocked"),
        ),
        (
            "PUT",
            "/todos/live/completion",
            completed("too-early-complete", 3, false),
        ),
        ("DELETE", "/todos/live", remove("too-early-delete", 3)),
    ] {
        assert_eq!(
            call(&restored, &s, &ra, method, path, Some(&body)).body["error"],
            "baseline_required"
        );
    }
    assert_eq!(
        pull(&restored, &s, &ra, 3, 2).body["error"],
        "baseline_required"
    );
    assert_eq!(
        call(
            &restored,
            &s,
            &ra,
            "POST",
            "/sync/ack",
            Some(&json!({"cursor":6}))
        )
        .body["error"],
        "baseline_required"
    );
    let mut ca = Terminal::new(&restored, &s, ra.clone());
    let mut cb = Terminal::new(&restored, &s, rb.clone());
    ca.sync(&restored, &s);
    cb.sync(&restored, &s);
    assert!(ca.state == cb.state && ca.state == before_a.state);
    assert_eq!(ca.item("todo", "live")["completed"], true);
    assert_eq!(ca.item("todo", "gone")["deleted"], true);
    assert_eq!(ca.item("record", "live")["version"], 1);
    assert_eq!(
        call(&restored, &s, &ra, "GET", "/devices/me", None).body["baseline_required"],
        false
    );
    assert_eq!(
        call(&restored, &s, &rb, "GET", "/devices/me", None).body["baseline_required"],
        false
    );

    let fresh = create("new-create", "new", "new generation");
    let success = post(&restored, &s, &ra, &fresh);
    assert_eq!(success.status, 200);
    assert!(post(&restored, &s, &ra, &fresh).body == success.body);
    cb.sync(&restored, &s);
    assert_eq!(cb.item("todo", "new")["version"], 1);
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
    assert_eq!(conflict.body["current"]["version"], 2);
    assert_eq!(
        complete(
            &restored,
            &s,
            &rb,
            "new",
            &completed("new-complete", 2, true)
        )
        .status,
        200
    );
    ca.sync(&restored, &s);
    assert_eq!(ca.item("todo", "new")["completed"], true);
    let undo = completed("new-undo", 3, false);
    let undone = complete(&restored, &s, &ra, "new", &undo);
    assert_eq!(undone.status, 200);
    assert!(complete(&restored, &s, &ra, "new", &undo).body == undone.body);
    cb.sync(&restored, &s);
    assert_eq!(cb.item("todo", "new")["completed"], false);
    let deletion = remove("new-delete", 4);
    let deleted = drop_todo(&restored, &s, &rb, "new", &deletion);
    assert_eq!(deleted.status, 200);
    ca.sync(&restored, &s);
    cb.sync(&restored, &s);
    assert!(ca.state == cb.state);
    assert_eq!(ca.item("todo", "new")["deleted"], true);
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
    let r = request_text_generation(
        &restored,
        &s.address,
        Some(&ra),
        "POST",
        "/todos",
        Some(&fresh.to_string()),
        Some(&old_generation),
    );
    assert_eq!(r.body["error"], "sync_generation_mismatch");
    let committed = restored.snapshot();
    let old_pid = s.pid;
    s.stop();
    let mut restarted = Server::start(&restored);
    assert_ne!(old_pid, restarted.pid);
    assert!(restored.generation() == generation);
    assert!(restored.snapshot() == committed);
    assert!(post(&restored, &restarted, &ra, &fresh).body == success.body);
    assert!(complete(&restored, &restarted, &ra, "new", &conflict_request).body == conflict.body);
    assert!(drop_todo(&restored, &restarted, &rb, "new", &deletion).body == deleted.body);
    assert_eq!(
        call(&restored, &restarted, &ra, "GET", "/devices/me", None).body["acknowledged_cursor"],
        ca.cursor
    );
    assert_eq!(
        call(&restored, &restarted, &rb, "GET", "/devices/me", None).body["acknowledged_cursor"],
        cb.cursor
    );
    assert_eq!(
        call(&restored, &restarted, &ra, "GET", "/todos/new", None).status,
        404
    );
    let rebackup = restored.directory.path().join("new-history-backup");
    backup_ok(&restored, "create", &restored.db, Some(&rebackup));
    backup_ok(&restored, "check", &rebackup, None);
    assert!(f.snapshot() == source_state && artifact_bytes(&artifact) == bytes);
    restarted.stop();
    s2.stop();
    original.stop();
    for fixture in [&f, &restored, &twice] {
        assert_no_pending(fixture);
    }
    restored.assert_no_credentials_in_logs(&restarted.log, &[&ra, &rb]);
    println!(
        "PASS todo restore: mixed typed baseline, versions/completion/tombstones/receipts retained; two independent histories; old credentials/generation denied; two reauthorized terminals continue and retain success/conflict/ack across PID {old_pid} -> {}",
        restarted.pid
    );
}

#[test]
fn todo_backup_validation_rejects_missing_structure_and_business_receipt_corruption() {
    let f = Fixture::new();
    let a = f.add("A");
    let _b = f.add("B");
    let mut s = Server::start(&f);
    assert_eq!(
        post(&f, &s, &a, &create("seed", "live", "valid")).status,
        200
    );
    assert_eq!(
        complete(&f, &s, &a, "live", &completed("done", 1, true)).status,
        200
    );
    assert_eq!(
        post(&f, &s, &a, &create("gone", "gone", "valid")).status,
        200
    );
    assert_eq!(
        drop_todo(&f, &s, &a, "gone", &remove("drop", 1)).status,
        200
    );
    assert_eq!(
        edit(&f, &s, &a, "live", &title("conflict", 1, "stale")).status,
        409
    );
    let artifact = f.directory.path().join("valid");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    let state = f.snapshot();
    for (case, sql) in [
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
            "invalid-first-state",
            "UPDATE sync_changes SET completed=1 WHERE todo_id='live' AND version=1",
        ),
        (
            "resurrected-state",
            "UPDATE todos SET deleted=0,title='revived',completed=0 WHERE id='gone'",
        ),
        (
            "missing-receipt",
            "DELETE FROM todo_requests WHERE request_id='seed'",
        ),
        (
            "duplicate-receipt",
            "INSERT INTO todo_requests SELECT device_id,'duplicate',json_set(request_json,'$.request_id','duplicate'),response_status,response_json,reference_sequence FROM todo_requests WHERE request_id='seed'",
        ),
        (
            "bad-request",
            "UPDATE todo_requests SET request_json=json_set(request_json,'$.operation.completed',false) WHERE request_id='done'",
        ),
        (
            "bad-response",
            "UPDATE todo_requests SET response_json=json_set(response_json,'$.todo.completed',false) WHERE request_id='done'",
        ),
        (
            "wrong-device",
            "UPDATE todo_requests SET device_id='B' WHERE request_id='seed'",
        ),
        (
            "bad-conflict",
            "UPDATE todo_requests SET response_json=json_set(response_json,'$.current.completed',false) WHERE request_id='conflict'",
        ),
        (
            "wrong-sequence",
            "UPDATE sqlite_sequence SET seq=seq+1 WHERE name='sync_changes'",
        ),
        ("unknown-future", "PRAGMA user_version=99"),
        (
            "wrong-type",
            "PRAGMA ignore_check_constraints=ON; UPDATE sync_changes SET entity_type='unknown' WHERE todo_id='live'",
        ),
    ] {
        let bad = f.directory.path().join(case);
        fs::create_dir(&bad).unwrap();
        fs::set_permissions(&bad, fs::Permissions::from_mode(0o700)).unwrap();
        copy_artifact_files(&artifact, &bad);
        let connection = Connection::open(bad.join("database.sqlite3")).unwrap();
        connection.execute_batch(sql).unwrap();
        connection.close().unwrap();
        rehash_artifact(&bad);
        let before = artifact_bytes(&bad);
        let target = f.directory.path().join(format!("restore-{case}"));
        assert_eq!(
            backup_command(&f, "check", &bad, None)
                .output()
                .unwrap()
                .status
                .code(),
            Some(1),
            "accepted inconsistent todo backup"
        );
        assert_eq!(
            backup_command(&f, "restore", &bad, Some(&target))
                .output()
                .unwrap()
                .status
                .code(),
            Some(1)
        );
        assert!(
            !target.exists() && artifact_bytes(&bad) == before,
            "invalid artifact was modified or published"
        );
        assert_no_pending(&f);
    }
    assert!(f.snapshot() == state);
    s.stop();
}
