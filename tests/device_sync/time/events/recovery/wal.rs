use super::*;

#[test]
fn calendar_online_backup_with_real_event_http_writes_includes_committed_wal_transactions() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    assert_eq!(
        post(&f, &s, &a, &create("first", "one", standard())).status,
        200
    );
    assert_eq!(
        post(
            &f,
            &s,
            &a,
            &create("gone", "gone", data(all_day("2026-10-24", "2026-10-27")))
        )
        .status,
        200
    );
    assert_eq!(
        drop_event(&f, &s, &a, "gone", &remove("drop", 1)).status,
        200
    );
    f.connection()
        .execute(
            "INSERT INTO _storage_probe(id,value) VALUES(1,?1)",
            ["p".repeat(8 * 1024 * 1024)],
        )
        .unwrap();
    let wal = f.connection();
    assert_eq!(
        wal.query_row("PRAGMA journal_mode=WAL", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "wal"
    );
    wal.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    wal.execute_batch("BEGIN; SELECT count(*) FROM events")
        .unwrap();
    assert_eq!(
        edit(
            &f,
            &s,
            &a,
            "one",
            &replace("wal-only", 1, data(all_day("2026-12-31", "2027-01-03")))
        )
        .status,
        200
    );
    let raw = f.directory.path().join("raw.sqlite3");
    fs::copy(&f.db, &raw).unwrap();
    assert_eq!(
        read_snapshot(&raw)
            .query_row("SELECT version FROM events WHERE id='one'", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        1
    );
    let artifact = f.directory.path().join("online");
    let mut child = backup_command(&f, "create", &f.db, Some(&artifact))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut writes = 0;
    let deadline = Instant::now() + Duration::from_secs(20);
    while child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline);
        let key = format!("during-{writes}");
        assert_eq!(
            post(&f, &s, &b, &create(&key, &key, standard())).status,
            200
        );
        writes += 1;
    }
    assert!(child.wait_with_output().unwrap().status.success());
    assert!(writes > 0);
    backup_ok(&f, "check", &artifact, None);
    let snapshot = read_snapshot(&artifact.join("database.sqlite3"));
    assert_eq!(
        snapshot
            .query_row("SELECT version FROM events WHERE id='one'", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        2
    );
    assert_eq!(snapshot.query_row("SELECT count(*) FROM events e LEFT JOIN sync_changes c ON c.event_id=e.id AND c.version=e.version WHERE c.sequence IS NULL OR c.event_data IS NOT e.data OR c.deleted IS NOT e.deleted",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    let mut statement=snapshot.prepare("SELECT event_id,version,deleted,event_data,sequence,device_id FROM sync_changes WHERE entity_type='event' ORDER BY sequence").unwrap();
    let mut rows = statement.query([]).unwrap();
    let mut count = 0;
    while let Some(row) = rows.next().unwrap() {
        let data: Option<String> = row.get(3).unwrap();
        let data: Value = data
            .map(|s| serde_json::from_str(&s).unwrap())
            .unwrap_or(Value::Null);
        let event = json!({"id":row.get::<_,String>(0).unwrap(),"version":row.get::<_,i64>(1).unwrap(),"deleted":row.get::<_,bool>(2).unwrap(),"data":data});
        let seq: i64 = row.get(4).unwrap();
        let device: String = row.get(5).unwrap();
        let receipts:Vec<String>=snapshot.prepare("SELECT response_json FROM event_requests WHERE device_id=?1 AND response_status=200 AND json_extract(response_json,'$.sequence')=?2").unwrap().query_map((&device,seq),|r|r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap();
        assert_eq!(receipts.len(), 1);
        assert!(
            serde_json::from_str::<Value>(&receipts[0]).unwrap()
                == json!({"event":event,"sequence":seq})
        );
        count += 1;
    }
    assert!(count >= 4);
    assert_eq!(
        edit(&f, &s, &a, "one", &replace("outside-update", 2, standard())).status,
        200
    );
    assert_eq!(
        post(&f, &s, &a, &create("outside", "outside", standard())).status,
        200
    );
    assert_eq!(
        snapshot
            .query_row("SELECT version FROM events WHERE id='one'", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        2
    );
    assert_eq!(
        snapshot
            .query_row("SELECT count(*) FROM events WHERE id='outside'", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap(),
        0
    );
    assert_eq!(
        wal.query_row("PRAGMA journal_mode", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "wal"
    );
    wal.execute_batch("ROLLBACK").unwrap();
    s.stop();
    assert_no_pending(&f);
    println!(
        "PASS calendar WAL snapshot: {writes} actual overlapping HTTP writes, {count} complete event transactions/receipts; WAL-only update included; later changes excluded"
    );
}
