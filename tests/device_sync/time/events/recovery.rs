use super::*;

#[test]
fn calendar_backup_restore_wal_and_corruption_rejection() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut original = Server::start(&f);
    let initial = create("shared", "shared", standard());
    assert_eq!(post(&f, &original, &a, &initial).status, 200);
    assert_eq!(
        post(&f, &original, &a, &create("gone", "gone", standard())).status,
        200
    );
    assert_eq!(
        drop_event(&f, &original, &b, "gone", &remove("delete", 1)).status,
        200
    );
    assert_eq!(
        push(
            &f,
            &original,
            &a,
            &put("shared", "shared", 0, "legacy fixture")
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &f,
            &original,
            &a,
            "POST",
            "/todos",
            Some(&json!({"request_id":"shared","id":"shared","base_version":0,"title":"模拟待办"}))
        )
        .status,
        200
    );
    let wal = f.connection();
    wal.pragma_update(None, "journal_mode", "WAL").unwrap();
    wal.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    wal.execute_batch("BEGIN; SELECT count(*) FROM events")
        .unwrap();
    let moved = edit(
        &f,
        &original,
        &b,
        "shared",
        &replace("move", 1, data(all_day("2026-12-31", "2027-01-03"))),
    );
    assert_eq!(moved.status, 200);
    let conflict = replace("old-conflict", 1, standard());
    assert_eq!(edit(&f, &original, &a, "shared", &conflict).status, 409);
    let mut before_a = Terminal::new(&f, &original, a.clone());
    before_a.sync(&f, &original);
    let artifact = f.directory.path().join("calendar-backup");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    wal.execute_batch("ROLLBACK").unwrap();
    let bytes = artifact_bytes(&artifact);
    let old = f.generation();
    assert_eq!(
        post(&f, &original, &a, &create("outside", "outside", standard())).status,
        200
    );
    let restored = restore_fixture(&artifact, "restore");
    assert_ne!(old, restored.generation());
    assert_eq!(
        restored.count("SELECT count(*) FROM events WHERE id='outside'"),
        0
    );
    assert_eq!(
        restored.count("SELECT baseline_sequence FROM sync_history"),
        6
    );
    let mut s = Server::start(&restored);
    assert_eq!(post(&restored, &s, &a, &initial).status, 401);
    let ra = restored.add("new-A");
    let rb = restored.add("new-B");
    assert_eq!(
        request_text_generation(
            &restored,
            &s.address,
            Some(&ra),
            "GET",
            "/events/shared",
            None,
            Some(&old)
        )
        .body["error"],
        "sync_generation_mismatch"
    );
    assert_eq!(
        post(&restored, &s, &ra, &create("early", "early", standard())).body["error"],
        "baseline_required"
    );
    let mut ca = Terminal::new(&restored, &s, ra.clone());
    let mut cb = Terminal::new(&restored, &s, rb.clone());
    ca.sync(&restored, &s);
    cb.sync(&restored, &s);
    assert!(ca.state == before_a.state && ca.state == cb.state);
    assert_eq!(ca.item("event", "gone")["deleted"], true);
    let new = create("fresh", "fresh", standard());
    let success = post(&restored, &s, &ra, &new);
    assert_eq!(success.status, 200);
    s.stop();
    let mut next = Server::start(&restored);
    assert!(post(&restored, &next, &ra, &new).body == success.body);
    next.stop();
    original.stop();

    assert_corruptions_rejected(
        &f,
        &artifact,
        &[
            ("missing-table", "DROP TABLE event_requests"),
            ("missing-index", "DROP INDEX events_timed_range"),
            (
                "current",
                "UPDATE events SET data=json_set(data,'$.title','changed') WHERE id='shared'",
            ),
            (
                "history",
                "UPDATE sync_changes SET event_data=json_set(event_data,'$.location','changed') WHERE event_id='shared' AND version=1",
            ),
            (
                "empty-interval",
                "UPDATE events SET data=json_set(data,'$.time.end_date','2026-12-31') WHERE id='shared'; UPDATE sync_changes SET event_data=json_set(event_data,'$.time.end_date','2026-12-31') WHERE event_id='shared' AND version=2",
            ),
            (
                "resurrection",
                "UPDATE events SET deleted=0,data=(SELECT event_data FROM sync_changes WHERE event_id='gone' AND version=1) WHERE id='gone'",
            ),
            (
                "wrong-request",
                "UPDATE event_requests SET request_json=json_set(request_json,'$.base_version',3) WHERE request_id='move'",
            ),
            (
                "wrong-conflict",
                "UPDATE event_requests SET response_json=json_set(response_json,'$.current.version',1) WHERE request_id='old-conflict'",
            ),
            ("future", "PRAGMA user_version=99"),
        ],
    );
    assert!(artifact_bytes(&artifact) == bytes);
    assert_no_pending(&f);
    assert_no_pending(&restored);
}
