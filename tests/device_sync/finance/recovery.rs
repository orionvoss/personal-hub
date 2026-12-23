use super::*;

#[test]
fn finance_gates_invalid_money_and_sql_rollback() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    assert_http_gates(
        &f,
        &s,
        &a,
        &[("POST", "/finance/commands", Some("not json"))],
    );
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

    let snapshot = || {
        sql_snapshot(
            &f.connection(),
            &[
                "SELECT json_array(id,kind,version,deleted,data,created_at,updated_at) FROM finance_entries ORDER BY id",
                "SELECT json_array(id,account_id,currency) FROM finance_endpoints ORDER BY id",
                "SELECT json_array(transaction_id,endpoint_id,date,delta) FROM finance_postings ORDER BY transaction_id,endpoint_id",
                "SELECT json_array(sequence,finance_id,finance_data) FROM object_changes ORDER BY sequence",
                "SELECT json_array(receipt_namespace,request_id,request_json,response_json) FROM finance_requests ORDER BY receipt_namespace,request_id",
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
fn finance_versions_currencies_boundaries_restart_and_wal_restore() {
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
    assert_eq!(removed(&f, &s, &a, "del-cny", "CNY", 3).status, 200);
    assert_eq!(balance(&f, &s, &a, "USD"), "-0.00000001");
    assert_eq!(balance(&f, &s, &a, "CNY"), "0");

    assert_eq!(
        push(&f, &s, &a, &put("project", "project", 0, "retained")).status,
        200
    );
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
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/events",
            Some(&json!({"request_id":"event","id":"event","base_version":0,"data":{"title":"event","time":{"type":"all_day","start_date":"2026-10-01","end_date":"2026-10-02"}}}))
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/event-series",
            Some(&json!({"request_id":"series","id":"series","base_version":0,"data":{"title":"series","time":{"type":"all_day","start_date":"2026-10-01","end_date":"2026-10-02"}},"rule":{"frequency":"daily","interval":1,"weekdays":[],"ending":{"type":"count","count":2}}}))
        )
        .status,
        200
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
    let mut ta = Terminal::new(&f, &s, a.clone());
    ta.sync(&f, &s);
    assert_eq!(
        ta.state
            .keys()
            .map(|(k, _)| k)
            .collect::<std::collections::HashSet<_>>()
            .len(),
        5
    );
    let artifact = f.directory.path().join("wal");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    let r1 = restore_fixture(&artifact, "one");
    let r2 = restore_fixture(&artifact, "two");
    assert_ne!(r1.generation(), r2.generation());
    assert_ne!(r1.generation(), f.generation());
    let ra = r1.add("restored-A");
    let rb = r1.add("restored-B");
    let mut rs = Server::start(&r1);
    assert_eq!(
        call(&r1, &rs, &a, "GET", "/finance/accounts", None).status,
        401
    );
    let mut ca = Terminal::new(&r1, &rs, ra);
    let mut cb = Terminal::new(&r1, &rs, rb);
    ca.sync(&r1, &rs);
    cb.sync(&r1, &rs);
    assert_eq!(ca.state, ta.state);
    assert_eq!(ca.state, cb.state);
    assert_eq!(ca.item("finance", "one")["deleted"], true);
    assert_eq!(ca.item("finance", "t")["deleted"], true);
    assert_eq!(balance(&r1, &rs, &ca.header, "cny"), "-4");
    assert_eq!(
        save(
            &r1,
            &rs,
            &ca.header,
            "new",
            "new",
            0,
            transaction("income", "2026-10-04", None, Some(("cny", "1")))
        )
        .status,
        200
    );
    rs.stop();
    drop(c);
    s.stop();
}

#[test]
fn finance_rehashed_corruption_is_rejected() {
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
    assert_corruptions_rejected(
        &f,
        &artifact,
        &[
            (
                "json-amount",
                "UPDATE finance_entries SET data=json_set(data,'$.to.amount','100000000') WHERE id='income'",
            ),
            (
                "bad-endpoint",
                "UPDATE finance_entries SET data=json_set(data,'$.to.endpoint','missing') WHERE id='income'",
            ),
            (
                "posting-delta",
                "UPDATE finance_postings SET delta=1 WHERE transaction_id='income'",
            ),
            (
                "missing-posting",
                "DELETE FROM finance_postings WHERE transaction_id='income'",
            ),
            (
                "missing-receipt",
                "DELETE FROM finance_requests WHERE request_id='income'",
            ),
            (
                "sync-mismatch",
                "UPDATE object_changes SET deleted=1 WHERE finance_id='income'",
            ),
        ],
    );
    assert_no_pending(&f);
}

#[test]
fn payment_replays_across_logins_and_conflict_after_project_write_is_backed_up() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let mut s = Server::start(&f);
    let a = program_header(&f, &key_login(&f, &s, &key, None, true));
    seed(&f, &s, &a);
    let payment = transaction("expense", "2026-10-03", Some(("cny", "1.12345678")), None);
    let first = save(&f, &s, &a, "pay", "food", 0, payment.clone());
    assert_eq!(first.status, 200);
    let b = program_header(&f, &key_login(&f, &s, &key, None, true));
    assert_eq!(
        save(&f, &s, &b, "pay", "food", 0, payment.clone()).body,
        first.body
    );
    assert_eq!(
        f.count("SELECT count(*) FROM finance_postings WHERE transaction_id='food'"),
        1
    );
    let project = push(&f, &s, &b, &put("new-project", "trip", 0, "trip"));
    assert_eq!(project.status, 200);
    let accounts = call(&f, &s, &a, "GET", "/finance/accounts", None);
    assert_eq!(accounts.body["reference_sequence"], first.body["sequence"]);
    let conflict = save(&f, &s, &b, "stale", "food", 0, payment);
    assert_eq!(conflict.status, 409);
    assert_eq!(
        conflict.body["reference_sequence"],
        project.body["sequence"]
    );
    let artifact = f.directory.path().join("payments");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    let target = f.directory.path().join("payments-restored");
    backup_ok(&f, "restore", &artifact, Some(&target));
    let db = Connection::open(target.join("database.sqlite3")).unwrap();
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM finance_postings WHERE transaction_id='food'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
    s.stop();
}
