use super::*;

#[test]
fn calendar_restore_wal_backup_recovery_full_baselines_and_strict_damage_rejection() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    series(&f, &s, &a, "one", 3);
    series(&f, &s, &a, "gone", 2);
    call(
        &f,
        &s,
        &a,
        "DELETE",
        "/event-series/one/instances/0",
        Some(&op("cancel", 1)),
    );
    call(
        &f,
        &s,
        &a,
        "PUT",
        "/event-series/one/instances/1",
        Some(&json!({"request_id":"move","base_version":2,"data":data("moved","2027-01-01")})),
    );
    call(
        &f,
        &s,
        &a,
        "DELETE",
        "/event-series/gone",
        Some(&op("delete", 1)),
    );
    call(
        &f,
        &s,
        &a,
        "POST",
        "/todos",
        Some(
            &json!({"request_id":"todo","id":"todo","base_version":0,"title":"planned","deadline":{"type":"date","date":"2026-10-26"},
        "plan":{"start_at":"2026-10-26T01:00:00.123456789Z","end_at":"2026-10-26T02:00:00.987654321Z","time_zone":"UTC"}}),
        ),
    );
    call(
        &f,
        &s,
        &a,
        "POST",
        "/events",
        Some(
            &json!({"request_id":"event","id":"event","base_version":0,"data":data("single","2026-10-26")}),
        ),
    );
    push(&f, &s, &a, &put("record", "record", 0, "fixture"));
    let wal = f.connection();
    wal.pragma_update(None, "journal_mode", "WAL").unwrap();
    wal.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    wal.execute_batch("BEGIN; SELECT count(*) FROM calendar_series")
        .unwrap();
    let request = op("wal-restore", 3);
    let success = restore(&f, &s, &a, "one", 0, &request);
    assert_eq!(success.status, 200);
    let conflict = restore(&f, &s, &b, "one", 1, &op("stale", 3));
    assert_eq!(conflict.status, 409);
    let raw = f.directory.path().join("raw.sqlite3");
    fs::copy(&f.db, &raw).unwrap();
    assert_eq!(
        read_snapshot(&raw)
            .query_row(
                "SELECT version FROM calendar_series WHERE id='one'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        3
    );
    let artifact = f.directory.path().join("wal");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    assert_eq!(
        read_snapshot(&artifact.join("database.sqlite3"))
            .query_row(
                "SELECT version FROM calendar_series WHERE id='one'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        4
    );
    wal.execute_batch("ROLLBACK").unwrap();
    let r = restore_fixture(&artifact, "restored");
    assert_ne!(f.generation(), r.generation());
    let ra = r.add("new-A");
    let rb = r.add("new-B");
    let mut rs = Server::start(&r);
    assert_eq!(restore(&r, &rs, &a, "one", 1, &op("old", 4)).status, 401);
    assert_eq!(
        restore(&r, &rs, &ra, "one", 1, &op("early", 4)).body["error"],
        "baseline_required"
    );
    for h in [&ra, &rb] {
        let mut t = Terminal::new(&r, &rs, h.clone());
        t.sync(&r, &rs);
        assert!(t.item("series", "one") == &success.body["series"]);
        assert_eq!(t.item("series", "gone")["deleted"], true);
        assert_eq!(
            t.item("todo", "todo")["plan"]["start_at"],
            "2026-10-26T01:00:00.123456789Z"
        );
        assert_eq!(t.item("event", "event")["version"], 1);
        assert_eq!(t.item("record", "record")["version"], 1);
    }
    let after = op("after", 4);
    let result = restore(&r, &rs, &ra, "one", 1, &after);
    assert_eq!(result.status, 200);
    let old_generation = r.generation();
    let old_pid = rs.pid;
    rs.stop();
    let mut new = Server::start(&r);
    assert_ne!(new.pid, old_pid);
    assert_eq!(r.generation(), old_generation);
    assert!(restore(&r, &new, &ra, "one", 1, &after).body == result.body);
    let fresh = r.directory.path().join("fresh");
    backup_ok(&r, "create", &r.db, Some(&fresh));
    backup_ok(&r, "check", &fresh, None);
    for damage in [
        "UPDATE series_requests SET request_json=json_set(request_json,'$.operation.position',2) WHERE request_id='wal-restore'",
        "UPDATE series_requests SET response_json=json_set(response_json,'$.series.version',99) WHERE request_id='wal-restore'",
        "UPDATE calendar_series SET data=json_set(data,'$.exceptions',json('[]')) WHERE id='one'",
    ] {
        let bad = f.directory.path().join(format!("damage-{}", damage.len()));
        fs::create_dir(&bad).unwrap();
        copy_artifact_files(&artifact, &bad);
        let c = Connection::open(bad.join("database.sqlite3")).unwrap();
        c.execute_batch(damage).unwrap();
        c.close().unwrap();
        rehash_artifact(&bad);
        assert!(
            !backup_command(&f, "check", &bad, None)
                .output()
                .unwrap()
                .status
                .success()
        );
    }
    new.stop();
    s.stop();
}
