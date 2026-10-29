use super::*;

#[test]
fn live_http_writes_and_uncheckpointed_wal_are_captured_as_one_committed_state() {
    let (fixture, mut server, headers) = seeded();
    fixture
        .connection()
        .execute(
            "INSERT INTO _storage_probe(id,value) VALUES(1,?1)",
            ["p".repeat(4 * 1024 * 1024)],
        )
        .unwrap();
    let wal = fixture.connection();
    let mode: String = wal
        .query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    wal.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    wal.execute_batch("BEGIN; SELECT count(*) FROM sync_changes;")
        .unwrap();
    assert_eq!(
        push(
            &fixture,
            &server,
            &headers[0],
            &put("wal-only", "wal-only", 0, "committed in WAL")
        )
        .status,
        200
    );
    let wal_path = PathBuf::from(format!("{}-wal", fixture.db.display()));
    assert!(fs::metadata(&wal_path).unwrap().len() > 0);
    let raw_copy = fixture
        .directory
        .path()
        .join("ordinary-copy-is-insufficient.sqlite3");
    fs::copy(&fixture.db, &raw_copy).unwrap();
    assert_eq!(
        read_snapshot(&raw_copy)
            .query_row(
                "SELECT count(*) FROM sync_records WHERE id='wal-only'",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
    let artifact = fixture.directory.path().join("concurrent backup");
    let mut child = backup_command(&fixture, "create", &fixture.db, Some(&artifact))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut concurrent = 0;
    let deadline = Instant::now() + Duration::from_secs(10);
    while child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "concurrent backup took too long");
        let response = push(
            &fixture,
            &server,
            &headers[1],
            &put(
                &format!("during-backup-{concurrent}"),
                "concurrent",
                concurrent,
                "atomic mutation",
            ),
        );
        assert_eq!(response.status, 200);
        concurrent += 1;
    }
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "concurrent snapshot failed");
    assert!(
        concurrent > 0,
        "no HTTP write overlapped the backup command"
    );
    backup_ok(&fixture, "check", &artifact, None);
    let snapshot = read_snapshot(&artifact.join("database.sqlite3"));
    assert_eq!(
        snapshot
            .query_row(
                "SELECT count(*) FROM sync_records WHERE id='wal-only'",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        1
    );
    assert_eq!(
        snapshot
            .query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0))
            .unwrap(),
        "ok"
    );
    assert_eq!(snapshot.query_row(
        "SELECT count(*) FROM sync_records r JOIN sync_changes c ON c.record_id=r.id AND c.version=r.version
         WHERE r.content IS NOT c.content OR r.deleted IS NOT c.deleted", [], |row| row.get::<_, i64>(0)).unwrap(), 0);
    let mut changes = snapshot.prepare("SELECT sequence,record_id,version,deleted,content,device_id FROM sync_changes ORDER BY sequence").unwrap();
    let mut rows = changes.query([]).unwrap();
    let mut change_count = 0;
    while let Some(row) = rows.next().unwrap() {
        let sequence: i64 = row.get(0).unwrap();
        let record = json!({"id": row.get::<_, String>(1).unwrap(), "version": row.get::<_, i64>(2).unwrap(),
            "deleted": row.get::<_, bool>(3).unwrap(), "content": row.get::<_, Option<String>>(4).unwrap()});
        let device: String = row.get(5).unwrap();
        let success: String = snapshot.query_row(
            "SELECT response_json FROM sync_requests WHERE device_id=?1 AND response_status=200 AND json_extract(response_json,'$.sequence')=?2",
            (&device, sequence), |row| row.get(0)).unwrap();
        assert!(
            serde_json::from_str::<Value>(&success).unwrap()
                == json!({"record": record, "sequence": sequence}),
            "transaction receipt and change snapshot differ"
        );
        change_count += 1;
    }
    assert!(change_count >= 6);
    assert_eq!(
        wal.query_row("PRAGMA journal_mode", [], |row| row.get::<_, String>(0))
            .unwrap(),
        "wal"
    );
    assert_eq!(
        push(
            &fixture,
            &server,
            &headers[0],
            &put("after-concurrent-backup", "after", 0, "service still works")
        )
        .status,
        200
    );
    assert_eq!(
        snapshot
            .query_row(
                "SELECT count(*) FROM sync_records WHERE id='after'",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
    wal.execute_batch("ROLLBACK").unwrap();
    server.stop();
    assert_no_pending(&fixture);
    println!(
        "PASS live WAL backup: {concurrent} overlapping HTTP writes; {change_count} complete changes/receipts; uncheckpointed row included; source journal mode retained"
    );
}
