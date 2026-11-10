use super::*;
#[test]
fn finance_versions_idempotency_permanent_delete_restart_and_all_type_baseline() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    seed(&f, &s, &a);
    let data = transaction("income", "2026-10-02", None, Some(("cny", "1.000000000")));
    let one = save(&f, &s, &a, "same", "one", 0, data.clone());
    assert_eq!(one.status, 200);
    let mut equivalent = data.clone();
    equivalent["to"]["amount"] = json!("+01");
    assert_eq!(
        save(&f, &s, &a, "same", "one", 0, equivalent).body,
        one.body
    );
    assert_eq!(
        save(&f, &s, &a, "same", "different", 0, data.clone()).body["error"],
        "idempotency_key_reused"
    );
    let (x, y) = thread::scope(|scope| {
        let x = scope.spawn(|| {
            save(
                &f,
                &s,
                &a,
                "race-a",
                "one",
                1,
                transaction("expense", "2026-10-02", Some(("cny", "2")), None),
            )
        });
        let y = scope.spawn(|| {
            save(
                &f,
                &s,
                &b,
                "race-b",
                "one",
                1,
                transaction("income", "2026-10-02", None, Some(("usd", "3"))),
            )
        });
        (x.join().unwrap(), y.join().unwrap())
    });
    assert!([x.status, y.status] == [200, 409] || [x.status, y.status] == [409, 200]);
    assert_eq!(removed(&f, &s, &a, "del", "one", 2).status, 200);
    assert_eq!(
        save(&f, &s, &a, "new-key", "one", 0, data).body["error"],
        "finance_deleted"
    );
    let rec = put("record", "record", 0, "retained");
    assert_eq!(push(&f, &s, &a, &rec).status, 200);
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/todos",
            Some(&json!({"request_id":"todo","id":"todo","base_version":0,"title":"todo"}))
        )
        .status,
        200
    );
    assert_eq!(call(&f,&s,&a,"POST","/events",Some(&json!({"request_id":"event","id":"event","base_version":0,"data":{"title":"event","time":{"type":"all_day","start_date":"2026-10-01","end_date":"2026-10-02"}}}))).status,200);
    assert_eq!(call(&f,&s,&a,"POST","/event-series",Some(&json!({"request_id":"series","id":"series","base_version":0,"data":{"title":"series","time":{"type":"all_day","start_date":"2026-10-01","end_date":"2026-10-02"}},"rule":{"frequency":"daily","interval":1,"weekdays":[],"ending":{"type":"count","count":2}}}))).status,200);
    let mut ta = Terminal::new(&f, &s, a.clone());
    let mut tb = Terminal::new(&f, &s, b.clone());
    ta.sync(&f, &s);
    tb.sync(&f, &s);
    assert_eq!(ta.state, tb.state);
    assert_eq!(ta.item("finance", "one")["deleted"], true);
    assert_eq!(
        ta.state
            .keys()
            .map(|(k, _)| k)
            .collect::<std::collections::HashSet<_>>()
            .len(),
        5
    );
    let pid = s.pid;
    s.stop();
    let mut s = Server::start(&f);
    assert_ne!(pid, s.pid);
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "same",
            "one",
            0,
            transaction("income", "2026-10-02", None, Some(("cny", "1")))
        )
        .body,
        one.body
    );
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "race-a",
            "one",
            1,
            transaction("expense", "2026-10-02", Some(("cny", "2")), None)
        )
        .body,
        x.body
    );
    let artifact = f.directory.path().join("all-types");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    let restored = restore_fixture(&artifact, "restored");
    let ra = restored.add("restored-A");
    let rb = restored.add("restored-B");
    let mut rs = Server::start(&restored);
    assert_ne!(restored.generation(), f.generation());
    assert_eq!(
        call(&restored, &rs, &a, "GET", "/finance/accounts", None).status,
        401
    );
    let denied = save(
        &restored,
        &rs,
        &ra,
        "blocked",
        "blocked",
        0,
        account("blocked", &[("blocked", "USD", "0", "2026-10-01")]),
    );
    assert_eq!(denied.body["error"], "baseline_required");
    let mut ca = Terminal::new(&restored, &rs, ra);
    let mut cb = Terminal::new(&restored, &rs, rb);
    ca.sync(&restored, &rs);
    cb.sync(&restored, &rs);
    assert_eq!(ca.state, ta.state);
    assert_eq!(ca.state, cb.state);
    assert_eq!(
        save(
            &restored,
            &rs,
            &ca.header,
            "new",
            "new",
            0,
            transaction("income", "2026-10-03", None, Some(("cny", "1")))
        )
        .status,
        200
    );
    rs.stop();
    s.stop();
}
#[test]
fn finance_real_sql_failure_rolls_back_authority_projection_history_receipt_and_sequence() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    seed(&f, &s, &a);
    let snapshot = || {
        sql_snapshot(
            &f.connection(),
            &[
                "SELECT json_array(id,kind,version,deleted,data,created_at,updated_at) FROM finance_entries ORDER BY id",
                "SELECT json_array(id,account_id,currency) FROM finance_endpoints ORDER BY id",
                "SELECT json_array(transaction_id,endpoint_id,date,delta) FROM finance_postings ORDER BY transaction_id,endpoint_id",
                "SELECT json_array(sequence,finance_id,finance_data) FROM sync_changes ORDER BY sequence",
                "SELECT json_array(device_id,request_id,request_json,response_json) FROM finance_requests ORDER BY device_id,request_id",
                "SELECT json_array(name,seq) FROM sqlite_sequence ORDER BY name",
            ],
        )
    };
    let before = snapshot();
    f.connection().execute_batch("CREATE TRIGGER fail_finance BEFORE INSERT ON finance_requests WHEN NEW.request_id='fail' BEGIN SELECT RAISE(ABORT,'fixture'); END;").unwrap();
    let data = transaction(
        "transfer",
        "2026-10-03",
        Some(("cny", "1")),
        Some(("usd", "0.1")),
    );
    assert_eq!(
        save(&f, &s, &a, "fail", "fail", 0, data.clone()).status,
        500
    );
    assert_eq!(snapshot(), before);
    f.connection()
        .execute_batch("DROP TRIGGER fail_finance")
        .unwrap();
    assert_eq!(save(&f, &s, &a, "fail", "fail", 0, data).status, 200);
    assert_eq!(balance(&f, &s, &a, "cny"), "99");
    s.stop();
}
#[test]
fn finance_auth_generation_protocol_precedence_and_invalid_money_are_write_free() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    for (header, generation, protocol, expected) in [
        (None, None, None, "unauthorized"),
        (Some(a.as_path()), None, None, "sync_generation_required"),
        (
            Some(a.as_path()),
            Some("f".repeat(64)),
            Some("6"),
            "sync_generation_mismatch",
        ),
        (
            Some(a.as_path()),
            Some(f.generation()),
            Some("6"),
            "sync_protocol_upgrade_required",
        ),
    ] {
        let r = request_headers(
            &f,
            &s.address,
            header,
            "POST",
            "/finance/commands",
            Some("not json"),
            (generation.as_deref(), protocol),
        );
        assert_eq!(r.body["error"], expected);
    }
    seed(&f, &s, &a);
    for money in ["0", "-1", "92233720368.54775808", "0.000000001", "1e2"] {
        let r = save(
            &f,
            &s,
            &a,
            "bad",
            "bad",
            0,
            transaction("income", "2026-10-02", None, Some(("cny", money))),
        );
        assert_eq!(r.status, 400, "{money}: {}", r.body);
    }
    assert_eq!(
        f.count("SELECT count(*) FROM finance_requests WHERE request_id='bad'"),
        0
    );
    s.stop();
}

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
    assert_eq!(r.count("PRAGMA user_version"), 15);
    assert_eq!(r.count("SELECT count(*) FROM finance_entries"), 0);
    assert_eq!(r.rows("SELECT json_array(sequence,record_id,todo_id,version) FROM sync_changes ORDER BY sequence"),history);
    assert_eq!(r.rows("SELECT response_json FROM sync_requests"), receipts);
    let mut s = Server::start(&f);
    assert_eq!(f.rows("SELECT response_json FROM sync_requests"), receipts);
    assert_eq!(f.count("SELECT count(*) FROM finance_entries"), 0);
    s.stop();
}
#[test]
fn finance_eight_currencies_minimum_boundary_and_full_edit_matrix() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    let codes = ["CNY", "GBP", "USD", "EUR", "JPY", "HKD", "SGD", "AUD"];
    let cs: Vec<_> = codes
        .iter()
        .map(|code| (*code, *code, "0", "2026-10-01"))
        .collect();
    assert_eq!(
        save(&f, &s, &a, "a", "a", 0, account("eight", &cs)).status,
        200
    );
    for code in codes {
        assert_eq!(
            save(
                &f,
                &s,
                &a,
                code,
                code,
                0,
                transaction("expense", "2026-10-02", Some((code, "0.00000001")), None)
            )
            .status,
            200
        );
        assert_eq!(balance(&f, &s, &a, code), "-0.00000001");
    }
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "min",
            "min",
            0,
            account(
                "min",
                &[("min-ep", "USD", "-92233720368.54775808", "2026-10-01")]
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
            "min-bad",
            "min-bad",
            0,
            transaction(
                "expense",
                "2026-10-02",
                Some(("min-ep", "0.00000001")),
                None
            )
        )
        .body["error"],
        "balance_overflow"
    );
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "minimum",
            "min-in",
            0,
            transaction("income", "2026-10-02", None, Some(("min-ep", "0.00000001")))
        )
        .status,
        200
    );
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "move",
            "CNY",
            1,
            transaction("expense", "2026-10-03", Some(("USD", "1")), None)
        )
        .status,
        200
    );
    assert_eq!(balance(&f, &s, &a, "CNY"), "0");
    assert_eq!(balance(&f, &s, &a, "USD"), "-1.00000001");
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "type",
            "CNY",
            2,
            transaction(
                "transfer",
                "2026-10-04",
                Some(("USD", "2")),
                Some(("CNY", "10"))
            )
        )
        .status,
        200
    );
    assert_eq!(balance(&f, &s, &a, "USD"), "-2.00000001");
    assert_eq!(balance(&f, &s, &a, "CNY"), "10");
    assert_eq!(removed(&f, &s, &a, "del", "CNY", 3).status, 200);
    assert_eq!(balance(&f, &s, &a, "USD"), "-0.00000001");
    assert_eq!(balance(&f, &s, &a, "CNY"), "0");
    s.stop();
}
