use super::*;

#[test]
fn deadlines_strict_backup_rejects_state_history_requests_and_receipt_corruption() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    for id in ["live", "clear", "gone"] {
        assert_eq!(
            call(
                &f,
                &s,
                &a,
                "POST",
                "/todos",
                Some(&create(id, id, date("2026-10-26")))
            )
            .status,
            200
        );
    }
    assert_eq!(
        set(
            &f,
            &s,
            &a,
            "live",
            &change("instant", 1, point("2026-10-26T10:00:00.123456789Z"))
        )
        .status,
        200
    );
    assert_eq!(
        set(&f, &s, &a, "clear", &change("cleared", 1, Value::Null)).status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/todos/gone",
            Some(&json!({"request_id":"deleted","base_version":1}))
        )
        .status,
        200
    );
    assert_eq!(
        set(&f, &s, &a, "live", &change("conflict", 1, Value::Null)).status,
        409
    );
    let source = f.directory.path().join("valid");
    backup_ok(&f, "create", &f.db, Some(&source));
    let original = artifact_bytes(&source);
    let cases = [
        "UPDATE todos SET deadline=NULL WHERE id='live'",
        "UPDATE sync_changes SET deadline=NULL WHERE todo_id='live' AND version=1",
        "UPDATE todos SET deadline='{\"type\":\"date\",\"date\":\"2026-02-30\"}' WHERE id='live'; UPDATE sync_changes SET deadline='{\"type\":\"date\",\"date\":\"2026-02-30\"}' WHERE todo_id='live' AND version=2",
        "UPDATE sync_changes SET deadline=json_set(deadline,'$.at','2026-10-26T10:00:00.1234567890Z') WHERE todo_id='live' AND version=2",
        "UPDATE sync_changes SET deadline=json_set(deadline,'$.time_zone','invalid') WHERE todo_id='live' AND version=2",
        "UPDATE sync_changes SET deadline='{\"date\":\"2026-10-26\",\"type\":\"date\"}' WHERE todo_id='live' AND version=1",
        "UPDATE todo_requests SET request_json=json_set(request_json,'$.operation.deadline',NULL) WHERE request_id='instant'",
        "UPDATE todo_requests SET response_json=json_remove(response_json,'$.todo.deadline') WHERE request_id='live'",
        "UPDATE todo_requests SET response_json=json_set(response_json,'$.todo.deadline',NULL) WHERE request_id='cleared'",
        "UPDATE todo_requests SET response_json=json_remove(response_json,'$.current.deadline') WHERE request_id='conflict'",
        "DELETE FROM todo_requests WHERE request_id='instant'",
        "UPDATE sync_changes SET deadline='{\"type\":\"date\",\"date\":\"2026-10-26\"}' WHERE todo_id='gone' AND deleted=1",
        "ALTER TABLE todos DROP COLUMN deadline",
    ];
    for (i, sql) in cases.iter().enumerate() {
        let bad = f.directory.path().join(format!("bad-{i}"));
        fs::create_dir(&bad).unwrap();
        copy_artifact_files(&source, &bad);
        let c = Connection::open(bad.join("database.sqlite3")).unwrap();
        c.execute_batch("PRAGMA foreign_keys=OFF; PRAGMA ignore_check_constraints=ON")
            .unwrap();
        c.execute_batch(sql).unwrap();
        c.close().unwrap();
        rehash_artifact(&bad);
        let bytes = artifact_bytes(&bad);
        assert!(
            !backup_command(&f, "check", &bad, None)
                .output()
                .unwrap()
                .status
                .success(),
            "deadline corruption accepted case {i}"
        );
        let dest = f.directory.path().join(format!("reject-{i}"));
        assert!(
            !backup_command(&f, "restore", &bad, Some(&dest))
                .output()
                .unwrap()
                .status
                .success()
        );
        assert!(!dest.exists() && artifact_bytes(&bad) == bytes);
    }
    assert!(artifact_bytes(&source) == original);
    s.stop();
    assert_no_pending(&f);
}
