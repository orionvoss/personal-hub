use super::*;

#[test]
fn reconciliation_candidate_receipt_and_decision_sql_failures_roll_back_and_rehashed_damage_is_rejected()
 {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    assert_eq!(
        push(&f, &s, &a, &put("seed", "note", 0, "base")).status,
        200
    );
    assert_eq!(
        push(&f, &s, &b, &put("remote", "note", 1, "remote")).status,
        200
    );
    f.connection().execute_batch("CREATE TRIGGER reject_conflict_receipt BEFORE INSERT ON sync_requests WHEN NEW.request_id='local' BEGIN SELECT RAISE(ABORT,'fixture-only'); END;").unwrap();
    let body = put("local", "note", 1, "local");
    let before = f.snapshot();
    assert_eq!(push(&f, &s, &a, &body).status, 500);
    assert_eq!(f.snapshot(), before);
    assert_eq!(f.count("SELECT count(*) FROM sync_conflicts"), 0);
    f.connection()
        .execute_batch("DROP TRIGGER reject_conflict_receipt")
        .unwrap();
    assert_eq!(push(&f, &s, &a, &body).status, 409);
    assert_eq!(f.count("SELECT count(*) FROM sync_conflicts"), 1);
    let id = conflict_id(&f, &s, &a, "local");
    let d = json!({"decision_id":"approved","expected_version":2,"action":"submit","confirm":true,"command":put("approved","note",2,"local")});
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            &format!("/sync/conflicts/{id}/decision"),
            Some(&d)
        )
        .status,
        200
    );
    f.connection().execute_batch("CREATE TRIGGER reject_decision_result BEFORE UPDATE ON sync_decisions BEGIN SELECT RAISE(ABORT,'fixture-only'); END;").unwrap();
    let before = f.snapshot();
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            &format!("/sync/conflicts/{id}/apply"),
            Some(&json!({"decision_id":"approved"}))
        )
        .status,
        500
    );
    assert_eq!(f.snapshot(), before);
    assert_eq!(
        f.count("SELECT count(*) FROM sync_requests WHERE request_id='approved'"),
        0
    );
    f.connection()
        .execute_batch("DROP TRIGGER reject_decision_result")
        .unwrap();
    let applied = call(
        &f,
        &s,
        &a,
        "POST",
        &format!("/sync/conflicts/{id}/apply"),
        Some(&json!({"decision_id":"approved"})),
    );
    assert_eq!(applied.status, 200);
    assert_eq!(
        f.count("SELECT version FROM sync_records WHERE id='note'"),
        3
    );
    let artifact = f.directory.path().join("with-conflicts");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    let original = artifact_bytes(&artifact);
    for (name, sql) in [
        (
            "candidate",
            "UPDATE sync_conflicts SET local_json=json_set(local_json,'$.content','forged')",
        ),
        (
            "result",
            "UPDATE sync_decisions SET result_json=json_set(result_json,'$.result.record.content','forged')",
        ),
        (
            "decision",
            "UPDATE sync_decisions SET decision_json=json_set(decision_json,'$.command.operation.content','forged')",
        ),
        (
            "second-success",
            "INSERT INTO sync_decisions
             SELECT 'also-approved',id,client_id,generation,
                json_object('decision_id','also-approved','expected_version',2,'action','keep_remote','confirm',json('true')),
                200,json_object('conflict_id',id,'decision_id','also-approved','result',
                    json_object('kept_remote',json('true'),'current',json(remote_json),'decision_id','also-approved'))
             FROM sync_conflicts",
        ),
        ("limit", "DELETE FROM owner_login_limit"),
        ("owner-epoch", "UPDATE owner_access SET epoch=epoch+1"),
    ] {
        let bad = f.directory.path().join(name);
        fs::create_dir(&bad).unwrap();
        copy_artifact_files(&artifact, &bad);
        let c = Connection::open(bad.join("database.sqlite3")).unwrap();
        c.execute_batch(sql).unwrap();
        c.close().unwrap();
        rehash_artifact(&bad);
        assert!(
            !backup_command(&f, "check", &bad, None)
                .output()
                .unwrap()
                .status
                .success(),
            "accepted forged {name}"
        );
    }
    assert_eq!(artifact_bytes(&artifact), original);
    let restored = restore_fixture(&artifact, "conflict-restore");
    let new = restored.add("new");
    let mut rs = Server::start(&restored);
    assert_eq!(
        call(&restored, &rs, &a, "GET", "/devices/me", None).status,
        401
    );
    let mut terminal = Terminal::new(&restored, &rs, new.clone());
    terminal.sync(&restored, &rs);
    assert_eq!(terminal.item("record", "note")["content"], "local");
    assert_eq!(
        call(
            &restored,
            &rs,
            &new,
            "POST",
            &format!("/sync/conflicts/{id}/apply"),
            Some(&json!({"decision_id":"approved"}))
        )
        .body["error"],
        "decision_not_found"
    );
    let restored_generation = restored.generation();
    assert_ne!(restored_generation, f.generation());
    rs.stop();
    s.stop();
}
