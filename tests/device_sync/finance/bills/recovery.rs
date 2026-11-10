use super::*;
#[test]
fn finance_bills_real_schema_eleven_upgrade_preserves_requests_receipts_history_and_generation() {
    let source = Fixture::new();
    let a = source.add("A");
    let mut s = Server::start(&source);
    seed_bills(&source, &s, &a);
    let old = save(
        &source,
        &s,
        &a,
        "old-tx",
        "old-tx",
        0,
        transaction("income", "2024-01-01", None, Some(("cny", "0.00000001"))),
    );
    assert_eq!(old.status, 200);
    let conflict = save(
        &source,
        &s,
        &a,
        "old-conflict",
        "old-tx",
        0,
        transaction("expense", "2024-01-01", Some(("cny", "1")), None),
    );
    assert_eq!(conflict.status, 409);
    s.stop();
    let f = Fixture::new();
    schema_eleven_copy(&source, &f.db);
    assert_eq!(f.count("PRAGMA user_version"), 11);
    let before = db_state(&f);
    let generation = f.generation();
    let backup = f.directory.path().join("schema-eleven");
    backup_ok(&f, "create", &f.db, Some(&backup));
    backup_ok(&f, "check", &backup, None);
    let mut s = Server::start(&f);
    assert_eq!(f.count("PRAGMA user_version"), 19);
    f.reauthorize_mock(&a);
    assert_eq!(f.generation(), generation);
    assert_eq!(db_state(&f), before);
    assert_eq!(
        f.count("SELECT count(*) FROM finance_entries WHERE kind IN('bill_plan','bill_period')"),
        0
    );
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "old-tx",
            "old-tx",
            0,
            transaction("income", "2024-01-01", None, Some(("cny", "0.00000001")))
        )
        .bytes,
        old.bytes
    );
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "old-conflict",
            "old-tx",
            0,
            transaction("expense", "2024-01-01", Some(("cny", "1")), None)
        )
        .bytes,
        conflict.bytes
    );
    let damaged = f.directory.path().join("old-new-operation");
    fs::create_dir(&damaged).unwrap();
    copy_artifact_files(&backup, &damaged);
    let c = Connection::open(damaged.join("database.sqlite3")).unwrap();
    let (reference, at): (i64, String) = c
        .query_row(
            "SELECT reference_sequence,as_of FROM finance_requests WHERE request_id='old-conflict'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    let request = json!({"request_id":"new-in-old","id":"missing","base_version":0,"operation":{"type":"end_bill"}});
    c.execute(
        "INSERT INTO finance_requests VALUES('A','new-in-old',?1,409,?2,?3,?4)",
        rusqlite::params![
            request.to_string(),
            json!({"error":"version_conflict","current":null,"reference_sequence":reference})
                .to_string(),
            reference,
            at
        ],
    )
    .unwrap();
    c.close().unwrap();
    rehash_artifact(&damaged);
    assert!(
        !backup_command(&f, "check", &damaged, None)
            .output()
            .unwrap()
            .status
            .success()
    );
    assert_eq!(
        create(&f, &s, &a, "new-plan", "2024-01", terms(31, "expense", "1")).status,
        200
    );
    s.stop();
}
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
    let b = f.directory.path().join("atomic");
    backup_ok(&f, "create", &f.db, Some(&b));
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
    let mutations = [
        "UPDATE finance_entries SET data=json_set(data,'$.revisions[0].terms.day',30) WHERE kind='bill_plan'",
        "UPDATE finance_entries SET data=json_set(data,'$.revisions[0].from_month','2024-02') WHERE kind='bill_plan'",
        "UPDATE finance_entries SET data=json_set(data,'$.ended_on',null) WHERE kind='bill_plan'",
        "UPDATE finance_entries SET data=json_set(data,'$.month','2024-02') WHERE kind='bill_period'",
        "UPDATE finance_entries SET data=json_set(data,'$.due_date','2024-01-30') WHERE kind='bill_period'",
        "UPDATE finance_entries SET data=json_set(data,'$.plan_id','missing') WHERE kind='bill_period'",
        "UPDATE finance_entries SET data=json_set(data,'$.plan_version',2) WHERE kind='bill_period'",
        "UPDATE finance_entries SET data=json_set(data,'$.terms.amount',2) WHERE kind='bill_period'",
        "UPDATE finance_entries SET data=json_set(data,'$.handling.transaction_id','missing') WHERE kind='bill_period'",
        "UPDATE finance_entries SET data=json_set(data,'$.handling.actual.from.amount',2) WHERE kind='bill_period'",
        "UPDATE finance_entries SET data=json_set(data,'$.handling.status','skipped') WHERE kind='bill_period'",
        "UPDATE finance_entries SET version=2 WHERE kind='bill_period'",
        "UPDATE finance_entries SET deleted=1,data=NULL WHERE kind='bill_period'",
        "UPDATE sync_changes SET finance_data=json_set(finance_data,'$.data.handling.transaction_id','missing') WHERE json_extract(finance_data,'$.kind')='bill_period'",
        "UPDATE finance_requests SET response_json=json_remove(response_json,'$.changes[0]') WHERE request_id='confirm'",
        "UPDATE finance_requests SET response_json=json_set(response_json,'$.changes[0].sequence',1) WHERE request_id='confirm'",
        "UPDATE finance_requests SET response_json=json_set(response_json,'$.changes[1].finance.data.month','2024-02') WHERE request_id='confirm'",
        "UPDATE finance_requests SET response_json=json_remove(response_json,'$.changes') WHERE request_id='confirm'",
        "UPDATE finance_requests SET response_json=json_set(response_json,'$.unchanged',0) WHERE request_id='noop'",
        "UPDATE finance_requests SET response_json=json_set(response_json,'$.reference_sequence',0) WHERE request_id='duplicate'",
    ];
    for (i, sql) in mutations.iter().enumerate() {
        let bad = f.directory.path().join(format!("bad-{i}"));
        fs::create_dir(&bad).unwrap();
        copy_artifact_files(&good, &bad);
        let c = Connection::open(bad.join("database.sqlite3")).unwrap();
        c.execute_batch(sql).unwrap();
        c.close().unwrap();
        rehash_artifact(&bad);
        let before = artifact_bytes(&bad);
        assert!(
            !backup_command(&f, "check", &bad, None)
                .output()
                .unwrap()
                .status
                .success(),
            "accepted corruption {i}"
        );
        assert_eq!(artifact_bytes(&bad), before);
    }
    s.stop();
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
