use super::*;

#[test]
fn recurrence_schema_six_backup_and_old_canonical_requests_and_receipts_remain_strict() {
    let f = Fixture::new();
    let (a, canonical, conflict_canonical) = seed_v6(&f);
    let artifact = f.directory.path().join("legacy-six");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    let bytes = artifact_bytes(&artifact);
    backup_ok(&f, "check", &artifact, None);
    assert_eq!(f.count("PRAGMA user_version"), 6);
    assert_eq!(
        read_snapshot(&artifact.join("database.sqlite3"))
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        6
    );
    for n in 0..2 {
        let restored = restore_fixture(&artifact, &format!("restore-{n}"));
        assert_eq!(restored.count("PRAGMA user_version"), 20);
        assert_eq!(restored.count("SELECT count(*) FROM calendar_series"), 0);
        assert_eq!(
            restored.rows(
                "SELECT request_json FROM event_requests WHERE request_id='legacy-event-create'"
            ),
            std::slice::from_ref(&canonical)
        );
        assert_eq!(
            restored.rows(
                "SELECT request_json FROM event_requests WHERE request_id='legacy-event-conflict'"
            ),
            std::slice::from_ref(&conflict_canonical)
        );
        let new = restored.add("new-A");
        let mut s = Server::start(&restored);
        let mut terminal = Terminal::new(&restored, &s, new.clone());
        terminal.sync(&restored, &s);
        assert_eq!(terminal.item("event", "legacy-event")["version"], 1);
        s.stop();
        assert_no_pending(&restored);
    }
    let mut s = Server::start(&f);
    assert_eq!(f.count("PRAGMA user_version"), 20);
    f.reauthorize_mock(&a);
    let body = json!({"request_id":"legacy-event-create","id":"legacy-event","base_version":0,"data":data("2026-10-25","2026-10-26")});
    let mut body = body;
    body["data"]["title"] = json!("legacy event");
    let receipt = call(&f, &s, &a, "POST", "/events", Some(&body));
    assert_eq!(receipt.status, 200);
    assert_eq!(receipt.body["event"]["version"], 1);
    body["request_id"] = json!("legacy-event-conflict");
    body.as_object_mut().unwrap().remove("id");
    let receipt = call(&f, &s, &a, "PUT", "/events/legacy-event", Some(&body));
    assert_eq!(receipt.status, 409);
    assert_eq!(
        f.rows("SELECT request_json FROM event_requests WHERE request_id='legacy-event-create'"),
        [canonical]
    );
    assert!(artifact_bytes(&artifact) == bytes);
    s.stop();
}
#[test]
fn recurrence_migration_seven_failure_after_log_rebuild_rolls_back_all_pending_versions() {
    for from in [4, 6] {
        let f = Fixture::new();
        if from == 6 {
            seed_v6(&f);
        } else {
            seed_v4(&f);
        }
        f.connection().execute_batch("CREATE TABLE series_requests(marker TEXT); INSERT INTO series_requests VALUES('retained fixture')").unwrap();
        let before = fs::read(&f.db).unwrap();
        let output = f.command().output().unwrap();
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains("migration 0007_recurring_events (version 7) failed")
        );
        assert_eq!(f.count("PRAGMA user_version"), from);
        assert!(fs::read(&f.db).unwrap() == before);
        assert_eq!(
            f.count("SELECT count(*) FROM sqlite_schema WHERE name='calendar_series'"),
            0
        );
        assert_eq!(
            f.rows("SELECT marker FROM series_requests"),
            ["retained fixture"]
        );
    }
}
