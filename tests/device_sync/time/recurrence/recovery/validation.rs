use super::*;

#[test]
fn recurrence_backup_strictly_rejects_rule_exception_history_and_receipt_corruption() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    assert_eq!(
        post(&f, &s, &a, &create("create", "one", standard(), daily())).status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/event-series/one/instances/1",
            Some(&instance("move", 1, data("2027-01-01", "2027-01-03")))
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/event-series/one/instances/2",
            Some(&remove("cancel", 2))
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/event-series/one/instances/0",
            Some(&instance("conflict", 1, standard()))
        )
        .status,
        409
    );
    let source = f.directory.path().join("good");
    backup_ok(&f, "create", &f.db, Some(&source));
    let source_bytes = artifact_bytes(&source);
    let cases = [
        "UPDATE calendar_series SET data=json_set(data,'$.rule.interval',0)",
        "UPDATE calendar_series SET data=json_set(data,'$.exceptions[0].position',999999)",
        "UPDATE calendar_series SET data=json_set(data,'$.exceptions[1].cancelled',json('false'))",
        "UPDATE calendar_series SET data=json_remove(data,'$.exceptions[1]'); UPDATE sync_changes SET series_data=json_remove(series_data,'$.exceptions[1]') WHERE entity_type='series' AND version=3",
        "UPDATE sync_changes SET series_data=json_set(series_data,'$.event.time.start_date','2026-02-30') WHERE entity_type='series' AND version=1",
        "UPDATE series_requests SET request_json=json_set(request_json,'$.operation.unhandled',null) WHERE request_id='move'",
        "UPDATE series_requests SET request_json=json_set(request_json,'$.operation.position',3) WHERE request_id='move'",
        "UPDATE series_requests SET response_json=json_set(response_json,'$.series.data.exceptions[0].position',4) WHERE request_id='move'",
        "UPDATE series_requests SET response_json=json_set(response_json,'$.current.version',1) WHERE request_id='conflict'",
        "DELETE FROM series_requests WHERE request_id='cancel'",
        "UPDATE series_requests SET response_json=json_set(response_json,'$.sequence',1) WHERE request_id='move'",
        "UPDATE calendar_series SET version=2",
        "DROP TABLE series_requests",
        "DROP TABLE calendar_series",
    ];
    for (i, sql) in cases.iter().enumerate() {
        let bad = f.directory.path().join(format!("bad-{i}"));
        fs::create_dir(&bad).unwrap();
        copy_artifact_files(&source, &bad);
        let c = Connection::open(bad.join("database.sqlite3")).unwrap();
        c.pragma_update(None, "foreign_keys", false).unwrap();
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
            "corruption accepted at case {i}"
        );
        let target = f.directory.path().join(format!("reject-{i}"));
        assert!(
            !backup_command(&f, "restore", &bad, Some(&target))
                .output()
                .unwrap()
                .status
                .success()
        );
        assert!(!target.exists());
        assert!(artifact_bytes(&bad) == bytes);
    }
    assert!(artifact_bytes(&source) == source_bytes);
    s.stop();
    assert_no_pending(&f);
}
