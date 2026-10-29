use super::*;

#[test]
fn live_todo_backup_contains_wal_and_atomic_business_history_during_http_writes() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    assert_eq!(
        post(&f, &s, &a, &create("first", "one", "initial")).status,
        200
    );
    assert_eq!(
        post(&f, &s, &a, &create("gone", "gone", "deleted")).status,
        200
    );
    assert_eq!(
        drop_todo(&f, &s, &a, "gone", &remove("drop", 1)).status,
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
        wal.query_row("PRAGMA journal_mode=WAL", [], |row| row.get::<_, String>(0))
            .unwrap(),
        "wal"
    );
    wal.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    wal.execute_batch("BEGIN; SELECT count(*) FROM todos;")
        .unwrap();
    assert_eq!(
        complete(&f, &s, &a, "one", &completed("wal-only", 1, true)).status,
        200
    );
    assert!(
        fs::metadata(PathBuf::from(format!("{}-wal", f.db.display())))
            .unwrap()
            .len()
            > 0
    );
    let raw = f.directory.path().join("ordinary-copy.sqlite3");
    fs::copy(&f.db, &raw).unwrap();
    assert_eq!(
        read_snapshot(&raw)
            .query_row("SELECT completed FROM todos WHERE id='one'", [], |row| row
                .get::<_, i64>(
                0
            ))
            .unwrap(),
        0
    );
    let artifact = f.directory.path().join("online-todo-snapshot");
    let mut child = backup_command(&f, "create", &f.db, Some(&artifact))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut writes = 0;
    let deadline = Instant::now() + Duration::from_secs(15);
    while child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "online backup timed out");
        assert_eq!(
            post(
                &f,
                &s,
                &b,
                &create(
                    &format!("during-{writes}"),
                    &format!("during-{writes}"),
                    "concurrent transaction"
                )
            )
            .status,
            200
        );
        writes += 1;
    }
    assert!(child.wait_with_output().unwrap().status.success());
    assert!(writes > 0, "no actual HTTP write overlapped backup command");
    backup_ok(&f, "check", &artifact, None);
    let snapshot = read_snapshot(&artifact.join("database.sqlite3"));
    assert_eq!(
        snapshot
            .query_row("SELECT completed FROM todos WHERE id='one'", [], |row| row
                .get::<_, i64>(
                0
            ))
            .unwrap(),
        1
    );
    assert_eq!(
        snapshot
            .query_row("SELECT deleted FROM todos WHERE id='gone'", [], |row| row
                .get::<_, i64>(
                0
            ))
            .unwrap(),
        1
    );
    assert_eq!(snapshot.query_row("SELECT count(*) FROM todos t LEFT JOIN sync_changes c ON c.todo_id=t.id AND c.version=t.version WHERE c.sequence IS NULL OR c.title IS NOT t.title OR c.completed IS NOT t.completed OR c.deleted IS NOT t.deleted",[],|row|row.get::<_,i64>(0)).unwrap(),0);
    let mut statement=snapshot.prepare("SELECT todo_id,version,deleted,title,completed,sequence,device_id FROM sync_changes WHERE entity_type='todo' ORDER BY sequence").unwrap();
    let mut rows = statement.query([]).unwrap();
    let mut events = 0;
    while let Some(row) = rows.next().unwrap() {
        let todo = json!({"id":row.get::<_,String>(0).unwrap(),"version":row.get::<_,i64>(1).unwrap(),"deleted":row.get::<_,bool>(2).unwrap(),"title":row.get::<_,Option<String>>(3).unwrap(),"completed":row.get::<_,Option<bool>>(4).unwrap()});
        let sequence: i64 = row.get(5).unwrap();
        let device: String = row.get(6).unwrap();
        let receipts:Vec<String>=snapshot.prepare("SELECT response_json FROM todo_requests WHERE device_id=?1 AND response_status=200 AND json_extract(response_json,'$.sequence')=?2").unwrap()
            .query_map((&device,sequence),|row|row.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap();
        assert_eq!(receipts.len(), 1);
        assert!(
            serde_json::from_str::<Value>(&receipts[0]).unwrap()
                == json!({"todo":todo,"sequence":sequence}),
            "snapshot transaction disagrees"
        );
        events += 1;
    }
    assert!(events >= 4);
    assert_eq!(
        edit(
            &f,
            &s,
            &a,
            "one",
            &title("after-backup", 2, "outside snapshot")
        )
        .status,
        200
    );
    assert_eq!(
        post(&f, &s, &a, &create("after", "after", "outside snapshot")).status,
        200
    );
    assert_eq!(
        snapshot
            .query_row("SELECT version FROM todos WHERE id='one'", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        2
    );
    assert_eq!(
        snapshot
            .query_row("SELECT count(*) FROM todos WHERE id='after'", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        wal.query_row("PRAGMA journal_mode", [], |row| row.get::<_, String>(0))
            .unwrap(),
        "wal"
    );
    wal.execute_batch("ROLLBACK").unwrap();
    s.stop();
    assert_no_pending(&f);
    println!(
        "PASS todo online backup: {writes} overlapping HTTP writes; {events} complete business events/receipts; WAL commit included; later changes excluded"
    );
}
