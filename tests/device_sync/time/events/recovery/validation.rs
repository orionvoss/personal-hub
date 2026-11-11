use super::*;

#[test]
fn calendar_backup_validator_rejects_business_time_history_receipt_and_schema_corruption() {
    let f = Fixture::new();
    let a = f.add("A");
    let _b = f.add("B");
    let mut s = Server::start(&f);
    assert_eq!(
        post(&f, &s, &a, &create("seed", "live", standard())).status,
        200
    );
    assert_eq!(
        edit(
            &f,
            &s,
            &a,
            "live",
            &replace("all", 1, data(all_day("2026-10-24", "2026-10-27")))
        )
        .status,
        200
    );
    assert_eq!(
        post(&f, &s, &a, &create("gone", "gone", standard())).status,
        200
    );
    assert_eq!(
        drop_event(&f, &s, &a, "gone", &remove("drop", 1)).status,
        200
    );
    assert_eq!(
        edit(&f, &s, &a, "live", &replace("conflict", 1, standard())).status,
        409
    );
    let artifact = f.directory.path().join("valid");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    let state = f.snapshot();
    for (case, sql) in [
        ("missing-table", "DROP TABLE event_requests"),
        ("missing-index", "DROP INDEX events_timed_range"),
        (
            "current",
            "UPDATE events SET data=json_set(data,'$.title','changed') WHERE id='live'",
        ),
        (
            "blank-title",
            "UPDATE events SET data=json_set(data,'$.title',char(8195)) WHERE id='live'",
        ),
        (
            "history",
            "UPDATE sync_changes SET event_data=json_set(event_data,'$.location','changed') WHERE event_id='live' AND version=1",
        ),
        (
            "invalid-date",
            "UPDATE events SET data=json_set(data,'$.time.start_date','2026-02-29') WHERE id='live'",
        ),
        (
            "empty-interval",
            "UPDATE events SET data=json_set(data,'$.time.end_date','2026-10-24') WHERE id='live'; UPDATE sync_changes SET event_data=json_set(event_data,'$.time.end_date','2026-10-24') WHERE event_id='live' AND version=2",
        ),
        (
            "unknown-zone",
            "UPDATE sync_changes SET event_data=json_set(event_data,'$.time.time_zone','Unknown') WHERE event_id='live' AND version=1",
        ),
        (
            "both-types",
            "UPDATE sync_changes SET event_data=json_set(event_data,'$.time.start_at','2026-10-24T00:00:00Z') WHERE event_id='live' AND version=2",
        ),
        (
            "resurrection",
            "UPDATE events SET deleted=0,data=(SELECT event_data FROM sync_changes WHERE event_id='gone' AND version=1) WHERE id='gone'",
        ),
        (
            "missing-receipt",
            "DELETE FROM event_requests WHERE request_id='seed'",
        ),
        (
            "duplicate-receipt",
            "INSERT INTO event_requests SELECT device_id,'duplicate',json_set(request_json,'$.request_id','duplicate'),response_status,response_json FROM event_requests WHERE request_id='seed'",
        ),
        (
            "wrong-request",
            "UPDATE event_requests SET request_json=json_set(request_json,'$.base_version',3) WHERE request_id='all'",
        ),
        (
            "wrong-response",
            "UPDATE event_requests SET response_json=json_set(response_json,'$.event.data.time.end_date','2026-10-28') WHERE request_id='all'",
        ),
        (
            "wrong-device",
            "UPDATE event_requests SET device_id='B' WHERE request_id='seed'",
        ),
        (
            "wrong-conflict",
            "UPDATE event_requests SET response_json=json_set(response_json,'$.current.version',1) WHERE request_id='conflict'",
        ),
        ("wrong-sequence", "UPDATE sqlite_sequence SET seq=seq+1"),
        ("future", "PRAGMA user_version=99"),
        (
            "missing-version",
            "PRAGMA ignore_check_constraints=ON; UPDATE sync_changes SET version=4 WHERE event_id='live' AND version=2",
        ),
    ] {
        let bad = f.directory.path().join(case);
        fs::create_dir(&bad).unwrap();
        fs::set_permissions(&bad, fs::Permissions::from_mode(0o700)).unwrap();
        copy_artifact_files(&artifact, &bad);
        let c = Connection::open(bad.join("database.sqlite3")).unwrap();
        c.execute_batch(sql).unwrap();
        c.close().unwrap();
        rehash_artifact(&bad);
        let bytes = artifact_bytes(&bad);
        let target = f.directory.path().join(format!("restore-{case}"));
        assert_eq!(
            backup_command(&f, "check", &bad, None)
                .output()
                .unwrap()
                .status
                .code(),
            Some(1),
            "corrupt calendar accepted"
        );
        assert_eq!(
            backup_command(&f, "restore", &bad, Some(&target))
                .output()
                .unwrap()
                .status
                .code(),
            Some(1)
        );
        assert!(!target.exists() && artifact_bytes(&bad) == bytes);
        assert_no_pending(&f);
    }
    assert!(f.snapshot() == state);
    s.stop();
}
