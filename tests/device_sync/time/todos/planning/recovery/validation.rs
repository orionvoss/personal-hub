use super::*;

#[test]
fn planning_strict_backup_rejects_rehashed_plan_state_history_operation_and_receipt_damage() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    assert_eq!(
        push(&f, &s, &a, &put("record", "record", 0, "fixture")).status,
        200
    );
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
        set(&f, &s, &a, "live", &change("move", 1, date("2026-10-27"))).status,
        200
    );
    assert_eq!(
        set(&f, &s, &a, "live", &change("conflict", 1, Value::Null)).status,
        409
    );
    let source = f.directory.path().join("valid-plan");
    backup_ok(&f, "create", &f.db, Some(&source));
    let original = artifact_bytes(&source);
    for (i,sql) in [
        "UPDATE todos SET plan=NULL WHERE id='live'",
        "UPDATE sync_changes SET plan=NULL WHERE todo_id='live' AND version=1",
        "UPDATE sync_changes SET plan=json_set(plan,'$.end_at',json_extract(plan,'$.start_at')) WHERE todo_id='live' AND version=2",
        "UPDATE sync_changes SET plan=json_set(plan,'$.start_at','2026-02-30T00:00:00.000000000Z') WHERE todo_id='live' AND version=2",
        "UPDATE sync_changes SET plan=json_set(plan,'$.start_at','2026-10-27T09:00:00.1234567890Z') WHERE todo_id='live' AND version=2",
        "UPDATE sync_changes SET plan=json_set(plan,'$.time_zone','bad') WHERE todo_id='live' AND version=2",
        "UPDATE sync_changes SET plan=json_set(plan,'$.count',2) WHERE todo_id='live' AND version=2",
        "UPDATE sync_changes SET plan=json_remove(plan,'$.end_at') WHERE todo_id='live' AND version=2",
        "UPDATE sync_changes SET plan='{\"time_zone\":\"UTC\",\"start_at\":\"2026-10-27T09:00:00.123456789Z\",\"end_at\":\"2026-10-27T10:00:00.987654321Z\"}' WHERE todo_id='live' AND version=2",
        "UPDATE todo_requests SET request_json=json_set(request_json,'$.operation.plan',NULL) WHERE request_id='move'",
        "UPDATE todo_requests SET response_json=json_remove(response_json,'$.todo.plan') WHERE request_id='live'",
        "UPDATE todo_requests SET response_json=json_set(response_json,'$.todo.plan',NULL) WHERE request_id='cleared'",
        "UPDATE todo_requests SET response_json=json_remove(response_json,'$.current.plan') WHERE request_id='conflict'",
        "DELETE FROM todo_requests WHERE request_id='move'",
        "UPDATE sync_changes SET plan='{}' WHERE todo_id='gone' AND deleted=1",
        "UPDATE sync_changes SET plan='{}' WHERE entity_type!='todo'",
        "ALTER TABLE todos DROP COLUMN extra_plans; ALTER TABLE todos DROP COLUMN plan",
    ].into_iter().enumerate() {
        if sql.contains("entity_type!='todo'") {continue;} // No such row in this fixture.
        let bad=f.directory.path().join(format!("bad-{i}"));fs::create_dir(&bad).unwrap();
        copy_artifact_files(&source, &bad);
        let c=Connection::open(bad.join("database.sqlite3")).unwrap();
        c.execute_batch("PRAGMA foreign_keys=OFF; PRAGMA ignore_check_constraints=ON").unwrap();c.execute_batch(sql).unwrap();c.close().unwrap();
        rehash_artifact(&bad);let bytes=artifact_bytes(&bad);
        assert!(!backup_command(&f,"check",&bad,None).output().unwrap().status.success(),"plan corruption accepted case {i}");
        let dest=f.directory.path().join(format!("reject-{i}"));
        assert!(!backup_command(&f,"restore",&bad,Some(&dest)).output().unwrap().status.success());
        assert!(!dest.exists()&&artifact_bytes(&bad)==bytes);
    }
    assert!(artifact_bytes(&source) == original);
    s.stop();
    assert_no_pending(&f);
}
