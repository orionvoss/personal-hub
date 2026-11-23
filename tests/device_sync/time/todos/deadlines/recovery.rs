use super::*;

#[test]
fn deadlines_wal_backup_restore_and_corruption_rejection() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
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
        set(&f, &s, &a, "clear", &change("clear-action", 1, Value::Null)).status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/todos/gone",
            Some(&json!({"request_id":"delete","base_version":1}))
        )
        .status,
        200
    );
    let wal = f.connection();
    wal.pragma_update(None, "journal_mode", "WAL").unwrap();
    wal.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    wal.execute_batch("BEGIN; SELECT count(*) FROM todos")
        .unwrap();
    let frozen = change(
        "wal-deadline",
        1,
        point("2026-10-27T01:30:00.123456789+08:00"),
    );
    let success = set(&f, &s, &a, "live", &frozen);
    assert_eq!(success.status, 200);
    let stale = change("stale", 1, Value::Null);
    let conflict = set(&f, &s, &b, "live", &stale);
    assert_eq!(conflict.status, 409);

    let artifact = f.directory.path().join("snapshot");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    wal.execute_batch("ROLLBACK").unwrap();
    let bytes = artifact_bytes(&artifact);
    let old = f.generation();
    let restored = restore_fixture(&artifact, "restored");
    assert_ne!(restored.generation(), old);
    let ra = restored.add("new-A");
    let mut rs = Server::start(&restored);
    assert_eq!(
        call(&restored, &rs, &a, "GET", "/todos/live", None).status,
        401
    );
    assert_eq!(
        set(
            &restored,
            &rs,
            &ra,
            "live",
            &change("early", 2, Value::Null)
        )
        .body["error"],
        "baseline_required"
    );
    let mut ta = Terminal::new(&restored, &rs, ra.clone());
    ta.sync(&restored, &rs);
    assert!(ta.item("todo", "live") == &success.body["todo"]);
    assert!(ta.item("todo", "clear").get("deadline").is_none());
    assert_eq!(ta.item("todo", "gone")["deleted"], true);
    let update = change("after-restore", 2, date("2026-12-31"));
    let result = set(&restored, &rs, &ra, "live", &update);
    assert_eq!(result.status, 200);
    rs.stop();
    let mut next = Server::start(&restored);
    assert!(set(&restored, &next, &ra, "live", &update).body == result.body);
    next.stop();
    assert!(set(&f, &s, &a, "live", &frozen).body == success.body);
    assert!(set(&f, &s, &b, "live", &stale).body == conflict.body);
    s.stop();

    assert_corruptions_rejected(
        &f,
        &artifact,
        &[
            (
                "null-deadline",
                "UPDATE todos SET deadline=NULL WHERE id='live'",
            ),
            (
                "history-null",
                "UPDATE sync_changes SET deadline=NULL WHERE todo_id='live' AND version=1",
            ),
            (
                "invalid-date",
                "UPDATE todos SET deadline='{\"type\":\"date\",\"date\":\"2026-02-30\"}' WHERE id='live'; UPDATE sync_changes SET deadline='{\"type\":\"date\",\"date\":\"2026-02-30\"}' WHERE todo_id='live' AND version=2",
            ),
            (
                "bad-zone",
                "UPDATE sync_changes SET deadline=json_set(deadline,'$.time_zone','invalid') WHERE todo_id='live' AND version=2",
            ),
            (
                "bad-req",
                "UPDATE todo_requests SET request_json=json_set(request_json,'$.operation.deadline',NULL) WHERE request_id='wal-deadline'",
            ),
            (
                "bad-res",
                "UPDATE todo_requests SET response_json=json_remove(response_json,'$.todo.deadline') WHERE request_id='live'",
            ),
            (
                "bad-conflict",
                "UPDATE todo_requests SET response_json=json_remove(response_json,'$.current.deadline') WHERE request_id='stale'",
            ),
            (
                "deleted-deadline",
                "UPDATE sync_changes SET deadline='{\"type\":\"date\",\"date\":\"2026-10-26\"}' WHERE todo_id='gone' AND deleted=1",
            ),
            ("drop-col", "ALTER TABLE todos DROP COLUMN deadline"),
        ],
    );
    assert!(artifact_bytes(&artifact) == bytes);
    assert_no_pending(&f);
    assert_no_pending(&restored);
}
