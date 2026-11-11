use super::*;

#[test]
fn finance_rehashed_corruption_is_rejected_for_money_references_history_projection_and_receipts() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    seed(&f, &s, &a);
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "income",
            "income",
            0,
            transaction("income", "2026-10-02", None, Some(("cny", "1")))
        )
        .status,
        200
    );
    assert_eq!(
        adjust(&f, &s, &a, "zero", "zero", 0, "101", "101", 1).status,
        200
    );
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "conflict",
            "income",
            0,
            transaction("expense", "2026-10-02", Some(("cny", "2")), None)
        )
        .status,
        409
    );
    let artifact = f.directory.path().join("valid");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    s.stop();
    for(i,sql)in[
 "UPDATE finance_entries SET data=' '||data WHERE id='income'",
 "UPDATE finance_entries SET data=json_set(data,'$.to.amount','100000000') WHERE id='income'",
 "UPDATE finance_entries SET data=json_set(data,'$.to.amount',1.5) WHERE id='income'",
 "UPDATE finance_entries SET data=json_set(data,'$.date','9999-12-31') WHERE id='income'",
 "UPDATE finance_entries SET data=json_set(data,'$.to.endpoint','missing') WHERE id='income'",
 "UPDATE finance_entries SET created_at='bad' WHERE id='income'",
 "UPDATE finance_postings SET delta=1 WHERE transaction_id='income'",
 "UPDATE finance_endpoints SET currency='USD' WHERE id='cny'",
 "DELETE FROM finance_postings WHERE transaction_id='income'",
 "DELETE FROM finance_requests WHERE request_id='income'",
 "UPDATE finance_requests SET response_json=json_set(response_json,'$.unchanged',false) WHERE request_id='zero'",
 "UPDATE finance_requests SET request_json=replace(request_json,'101','102') WHERE request_id='zero'",
 "UPDATE finance_requests SET reference_sequence=0 WHERE request_id='zero'",
 "UPDATE finance_requests SET response_json=json_set(response_json,'$.error','future_finance_date') WHERE request_id='conflict'",
 "UPDATE sync_changes SET finance_data=json_set(finance_data,'$.data.to.amount',-1) WHERE finance_id='income'",
 "UPDATE sync_changes SET deleted=1 WHERE finance_id='income'",
 "DELETE FROM finance_requests WHERE request_id='conflict'; UPDATE finance_entries SET deleted=1,data=NULL WHERE id='income'",
 ].iter().enumerate(){
  let damaged=f.directory.path().join(format!("damage-{i}"));fs::create_dir(&damaged).unwrap();copy_artifact_files(&artifact,&damaged);
  let c=Connection::open(damaged.join("database.sqlite3")).unwrap();c.execute_batch(sql).unwrap();c.close().unwrap();rehash_artifact(&damaged);
  let before=artifact_bytes(&damaged);
  let out=backup_command(&f,"check",&damaged,None).output().unwrap();assert!(!out.status.success(),"accepted damage {i}: {sql}");
  let target=f.directory.path().join(format!("restore-damage-{i}"));
  assert!(!backup_command(&f,"restore",&damaged,Some(&target)).output().unwrap().status.success());
  assert_eq!(artifact_bytes(&damaged),before);assert!(!target.exists());assert_no_pending(&f);
 }
}

#[test]
fn finance_wal_backup_replays_historical_settings_and_has_isolated_restore_identity() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    seed(&f, &s, &a);
    let c = f.connection();
    assert_eq!(
        c.query_row("PRAGMA journal_mode=WAL", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "wal"
    );
    c.execute_batch("PRAGMA wal_autocheckpoint=0").unwrap();
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "t",
            "t",
            0,
            transaction("income", "2026-10-02", None, Some(("cny", "1")))
        )
        .status,
        200
    );
    assert_eq!(removed(&f, &s, &a, "del-t", "t", 1).status, 200);
    // Current start may now be later; old history must still use the old opening date.
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "settings",
            "wallet",
            1,
            account(
                "new name",
                &[
                    ("cny", "CNY", "-3", "2026-10-03"),
                    ("usd", "USD", "0", "2026-10-03")
                ]
            )
        )
        .status,
        200
    );
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "latest",
            "latest",
            0,
            transaction("expense", "2026-10-04", Some(("cny", "1")), None)
        )
        .status,
        200
    );
    assert!(
        fs::metadata(format!("{}-wal", f.db.display()))
            .unwrap()
            .len()
            > 0
    );
    let artifact = f.directory.path().join("wal");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    let snap = read_snapshot(&artifact.join("database.sqlite3"));
    assert_eq!(
        snap.query_row("SELECT count(*) FROM finance_entries", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        4
    );
    drop(snap);
    let r1 = restore_fixture(&artifact, "one");
    let r2 = restore_fixture(&artifact, "two");
    assert_ne!(r1.generation(), r2.generation());
    assert_ne!(r1.generation(), f.generation());
    let ra = r1.add("restored");
    let mut rs = Server::start(&r1);
    let mut t = Terminal::new(&r1, &rs, ra);
    t.sync(&r1, &rs);
    assert_eq!(t.item("finance", "t")["deleted"], true);
    assert_eq!(balance(&r1, &rs, &t.header, "cny"), "-4");
    rs.stop();
    drop(c);
    s.stop();
}

#[test]
fn finance_old_schema_ten_backup_and_upgrade_preserve_time_history_and_empty_finance() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    assert_eq!(push(&f, &s, &a, &put("r", "r", 0, "legacy")).status, 200);
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/todos",
            Some(&json!({"request_id":"t","id":"t","base_version":0,"title":"legacy"}))
        )
        .status,
        200
    );
    s.stop();
    pre_finance_schema(&f, 10);
    let history = f.rows(
        "SELECT json_array(sequence,record_id,todo_id,version) FROM sync_changes ORDER BY sequence",
    );
    let receipts = f.rows("SELECT response_json FROM sync_requests");
    let source = fs::read(&f.db).unwrap();
    let artifact = f.directory.path().join("v10");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    assert_eq!(fs::read(&f.db).unwrap(), source);
    let r = restore_fixture(&artifact, "restored");
    assert_eq!(r.count("PRAGMA user_version"), 20);
    assert_eq!(r.count("SELECT count(*) FROM finance_entries"), 0);
    assert_eq!(r.rows("SELECT json_array(sequence,record_id,todo_id,version) FROM sync_changes ORDER BY sequence"),history);
    assert_eq!(r.rows("SELECT response_json FROM sync_requests"), receipts);
    let mut s = Server::start(&f);
    assert_eq!(f.rows("SELECT response_json FROM sync_requests"), receipts);
    assert_eq!(f.count("SELECT count(*) FROM finance_entries"), 0);
    s.stop();
}
