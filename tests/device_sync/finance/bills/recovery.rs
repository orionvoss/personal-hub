use super::*;

#[test]
fn finance_bills_real_sql_failures_roll_back_both_authorities_postings_receipt_and_sequences() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    seed_bills(&f, &s, &a);
    create(&f, &s, &a, "one", "2024-01", terms(31, "expense", "1"));
    for (month, trigger) in [
        (
            "2024-01",
            "CREATE TRIGGER fail_bill BEFORE INSERT ON finance_entries WHEN NEW.kind='bill_period' BEGIN SELECT RAISE(ABORT,'private test failure'); END;",
        ),
        (
            "2024-02",
            "CREATE TRIGGER fail_bill BEFORE INSERT ON sync_changes WHEN json_extract(NEW.finance_data,'$.kind')='bill_period' BEGIN SELECT RAISE(ABORT,'private test failure'); END;",
        ),
        (
            "2024-03",
            "CREATE TRIGGER fail_bill BEFORE INSERT ON finance_requests BEGIN SELECT RAISE(ABORT,'private test failure'); END;",
        ),
    ] {
        let p = period(&f, &s, &a, "one", month).body;
        let request = confirmation(
            &p,
            &format!("fault-{month}"),
            "0.00000001",
            p["reference"]["today"].as_str().unwrap(),
        );
        f.connection().execute_batch(trigger).unwrap();
        let before = db_state(&f);
        assert_eq!(post(&f, &s, &a, &request).status, 500);
        assert_eq!(db_state(&f), before);
        f.connection()
            .execute_batch("DROP TRIGGER fail_bill;")
            .unwrap();
        let success = post(&f, &s, &a, &request);
        assert_eq!(success.status, 200, "{}", success.body);
        assert_eq!(success.body["changes"].as_array().unwrap().len(), 2);
        assert_eq!(post(&f, &s, &a, &request).body, success.body);
    }
    s.stop();
}

#[test]
fn finance_bills_rehashed_rule_identity_links_handling_history_and_receipt_corruption_rejected() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    seed_bills(&f, &s, &a);
    create(&f, &s, &a, "one", "2024-01", terms(31, "expense", "1"));
    let p = first(&f, &s, &a, "one");
    let request = confirmation(
        &p,
        "confirm",
        "0.00000001",
        p["reference"]["today"].as_str().unwrap(),
    );
    assert_eq!(post(&f, &s, &a, &request).status, 200);
    assert_eq!(
        command(&f, &s, &a, "end", "one", 1, json!({"type":"end_bill"})).status,
        200
    );
    assert_eq!(
        command(&f, &s, &a, "noop", "one", 2, json!({"type":"end_bill"})).status,
        200
    );
    let mut conflict = request;
    conflict["request_id"] = json!("duplicate");
    assert_eq!(post(&f, &s, &a, &conflict).status, 409);
    let good = f.directory.path().join("good");
    backup_ok(&f, "create", &f.db, Some(&good));
    s.stop();
    assert_corruptions_rejected(
        &f,
        &good,
        &[
            (
                "plan-day",
                "UPDATE finance_entries SET data=json_set(data,'$.revisions[0].terms.day',30) WHERE kind='bill_plan'",
            ),
            (
                "plan-end",
                "UPDATE finance_entries SET data=json_set(data,'$.ended_on',null) WHERE kind='bill_plan'",
            ),
            (
                "period-plan",
                "UPDATE finance_entries SET data=json_set(data,'$.plan_id','missing') WHERE kind='bill_period'",
            ),
            (
                "period-amount",
                "UPDATE finance_entries SET data=json_set(data,'$.terms.amount',2) WHERE kind='bill_period'",
            ),
            (
                "handling-link",
                "UPDATE finance_entries SET data=json_set(data,'$.handling.transaction_id','missing') WHERE kind='bill_period'",
            ),
            (
                "receipt-changes",
                "UPDATE finance_requests SET response_json=json_remove(response_json,'$.changes[0]') WHERE request_id='confirm'",
            ),
        ],
    );
}

#[test]
fn finance_bills_wal_restore_cross_page_links_all_kinds_and_complete_baseline() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    seed_bills(&f, &s, &a);
    create(&f, &s, &a, "one", "2024-01", terms(31, "expense", "1"));
    assert_eq!(
        push(&f, &s, &a, &put("record", "record", 0, "baseline")).status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/todos",
            Some(&json!({"request_id":"todo","id":"todo","base_version":0,"title":"baseline"}))
        )
        .status,
        200
    );
    let event = json!({"title":"baseline","description":null,"location":null,"time":{"type":"all_day","start_date":"2024-01-01","end_date":"2024-01-02"}});
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/events",
            Some(&json!({"request_id":"event","id":"event","base_version":0,"data":event}))
        )
        .status,
        200
    );
    assert_eq!(call(&f,&s,&a,"POST","/event-series",Some(&json!({"request_id":"series","id":"series","base_version":0,"data":event,"rule":{"frequency":"monthly","interval":1,"weekdays":[],"ending":{"type":"count","count":2}}}))).status,200);
    let wal = f.connection();
    assert_eq!(
        wal.query_row("PRAGMA journal_mode=WAL", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "wal"
    );
    wal.execute_batch("PRAGMA wal_autocheckpoint=0").unwrap();
    let p = first(&f, &s, &a, "one");
    let request = confirmation(
        &p,
        "confirm",
        "0.00000001",
        p["reference"]["today"].as_str().unwrap(),
    );
    let done = post(&f, &s, &a, &request);
    assert_eq!(done.status, 200);
    let seq = done.body["reference_sequence"].as_i64().unwrap();
    let tx_page = pull(&f, &s, &a, seq, 1);
    assert_eq!(tx_page.body["changes"][0]["finance"]["kind"], "transaction");
    assert_eq!(tx_page.body["has_more"], true);
    let period_page = pull(&f, &s, &a, seq + 1, 1);
    assert_eq!(
        period_page.body["changes"][0]["finance"]["kind"],
        "bill_period"
    );
    assert!(
        fs::metadata(PathBuf::from(format!("{}-wal", f.db.display())))
            .unwrap()
            .len()
            > 0
    );
    let backup = f.directory.path().join("wal");
    backup_ok(&f, "create", &f.db, Some(&backup));
    let restored = restore_fixture(&backup, "restore");
    let independent = restore_fixture(&backup, "independent");
    assert_ne!(restored.generation(), independent.generation());
    assert_ne!(restored.generation(), f.generation());
    let ra = restored.add("new-A");
    let rb = restored.add("new-B");
    let mut rs = Server::start(&restored);
    assert_eq!(
        call(&restored, &rs, &a, "GET", "/finance/bills", None).status,
        401
    );
    let p = first(&restored, &rs, &ra, "one");
    let denied = command(
        &restored,
        &rs,
        &ra,
        "blocked",
        "new",
        0,
        json!({"type":"create_bill","start_month":"2024-01","terms":terms(1,"income","1"),"end_date":null}),
    );
    assert_eq!(denied.body["error"], "baseline_required");
    let mut x = Terminal::new(&restored, &rs, ra.clone());
    let mut y = Terminal::new(&restored, &rs, rb);
    x.sync(&restored, &rs);
    y.sync(&restored, &rs);
    assert_eq!(x.state, y.state);
    for kind in ["record", "todo", "event", "series", "finance"] {
        assert!(x.state.keys().any(|(k, _)| k == kind));
    }
    let id = p["period"]["id"].as_str().unwrap();
    let fact = x.item("finance", id);
    let linked = fact["data"]["handling"]["transaction_id"].as_str().unwrap();
    assert_eq!(
        x.item("finance", linked)["data"]["from"]["amount"],
        "0.00000001"
    );
    assert_eq!(
        post(
            &restored,
            &rs,
            &ra,
            &confirmation(&p, "again", "1", p["reference"]["today"].as_str().unwrap())
        )
        .status,
        409
    );
    assert_eq!(post(&f, &s, &a, &request).body, done.body);
    rs.stop();
    drop(wal);
    s.stop();
}
