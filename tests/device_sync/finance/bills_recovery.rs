use super::bills::{confirmation, create, db_state, first, period, post, seed_bills, terms};
use super::*;

#[test]
fn finance_bills_gates_paging_month_boundaries_limits_and_revocation() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    assert_http_gates(
        &f,
        &s,
        &a,
        &[
            ("GET", "/finance/bill-periods?status=bad", None),
            ("GET", "/finance/bills/bad%FF/periods/bad", None),
            ("POST", "/finance/commands", Some("not-json")),
        ],
    );
    seed_bills(&f, &s, &a);
    create(&f, &s, &a, "one", "0001-01", terms(31, "expense", "1"));
    let page = call(
        &f,
        &s,
        &a,
        "GET",
        "/finance/bill-periods?status=overdue&limit=2",
        None,
    );
    assert_eq!(page.status, 200, "{}", page.body);
    assert_eq!(page.body["periods"][0]["due_date"], "0001-01-31");
    assert_eq!(page.body["periods"][1]["due_date"], "0001-02-28");
    assert_eq!(page.body["has_more"], true);
    assert!(page.body["examined"].as_u64().unwrap() < 10);
    let path = format!(
        "/finance/bill-periods?status=overdue&limit=2&after_date={}&after_id={}&at_sequence={}&at_today={}",
        page.body["next"]["after_date"].as_str().unwrap(),
        page.body["next"]["after_id"].as_str().unwrap(),
        page.body["reference_sequence"],
        page.body["reference"]["today"].as_str().unwrap()
    );
    let next = call(&f, &s, &a, "GET", &path, None);
    assert_eq!(next.body["periods"][0]["month"], "0001-03");
    let far = call(
        &f,
        &s,
        &a,
        "GET",
        "/finance/bill-periods?status=future&start_date=9999-12-01",
        None,
    );
    assert_eq!(far.body["periods"].as_array().unwrap().len(), 1);
    assert_eq!(far.body["examined"], 1);
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "GET",
            &path.replace(
                page.body["reference"]["today"].as_str().unwrap(),
                "2000-01-01"
            ),
            None
        )
        .body["error"],
        "finance_refresh_required"
    );
    create(&f, &s, &a, "two", "2024-01", terms(29, "income", "1"));
    assert_eq!(
        call(&f, &s, &a, "GET", &path, None).body["error"],
        "finance_refresh_required"
    );
    for invalid_path in [
        "/finance/bill-periods?status=bad",
        "/finance/bill-periods?start_date=2024-02-30",
        "/finance/bill-periods?after_date=2024-01-01",
        "/finance/bill-periods?status=pending&status=due",
        "/finance/bills?limit=101",
    ] {
        assert_eq!(
            call(&f, &s, &a, "GET", invalid_path, None).status,
            400,
            "{invalid_path}"
        );
    }

    for day in [29, 30, 31] {
        let id = format!("anchor-{day}");
        let r = command(
            &f,
            &s,
            &a,
            &id,
            &id,
            0,
            json!({"type":"create_bill","start_month":"2024-01","terms":terms(day,"expense","1"),"end_date":"2024-02-29"}),
        );
        assert_eq!(r.status, 200, "{}", r.body);
        assert_eq!(period(&f, &s, &a, &id, "2023-12").status, 404);
        assert_eq!(
            period(&f, &s, &a, &id, "2024-02").body["period"]["due_date"],
            "2024-02-29"
        );
        assert_eq!(period(&f, &s, &a, &id, "2024-03").status, 404);
    }
    let date = call(&f, &s, &a, "GET", "/finance/accounts", None).body["reference"]["today"]
        .as_str()
        .unwrap()
        .to_owned();
    let month = &date[..7];
    let day = date[8..].parse::<u32>().unwrap();
    create(&f, &s, &a, "today", month, terms(day, "income", "1"));
    let due = call(&f, &s, &a, "GET", "/finance/bill-periods?status=due", None);
    assert!(
        due.body["periods"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["plan_id"] == "today")
    );
    assert_eq!(
        create(&f, &s, &a, "invalid", "2024-01", terms(32, "expense", "1")).status,
        400
    );
    // A runtime-only SQL fixture exercises the management cap without writing a second test framework.
    let c = f.connection();
    c.execute_batch("WITH RECURSIVE n(x) AS(VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<1001) INSERT INTO finance_entries SELECT printf('bulk-%04d',x),kind,version,deleted,data,created_at,updated_at FROM n,finance_entries WHERE id='today';").unwrap();
    assert_eq!(
        call(&f, &s, &a, "GET", "/finance/bill-periods", None).body["error"],
        "bill_query_limit"
    );
    let bounded = call(
        &f,
        &s,
        &a,
        "GET",
        "/finance/bill-periods?plan_id=today",
        None,
    );
    assert_eq!(bounded.status, 200);
    assert_eq!(bounded.body["periods"].as_array().unwrap().len(), 1);
    // The query cap is unrelated to the complete history stream.
    let mut terminal = Terminal::new(&f, &s, a.clone());
    terminal.sync(&f, &s);
    assert!(terminal.state.values().any(|s| s["id"] == "today"));

    assert!(f.admin(&["device", "revoke", "A"]).status.success());
    assert_eq!(
        call(&f, &s, &a, "GET", "/finance/bill-periods", None).status,
        401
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
            Some(&json!({"request_id":"todo","id":"todo","base_version":0,"title":"baseline","plan":{"date":"2024-01-01"}}))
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
    // Two zones more than one day apart exercise the actual date boundary
    // independently of the wall clock when this test runs.
    wal.execute("UPDATE hub_settings SET time_zone='Pacific/Kiritimati'", [])
        .unwrap();
    let p = first(&f, &s, &a, "one");
    assert_eq!(p["reference"]["time_zone"], "Pacific/Kiritimati");
    let request = confirmation(
        &p,
        "confirm",
        "0.00000001",
        p["reference"]["today"].as_str().unwrap(),
    );
    let done = post(&f, &s, &a, &request);
    assert_eq!(done.status, 200);
    let seq = done.body["reference_sequence"].as_i64().unwrap();
    wal.execute("UPDATE hub_settings SET time_zone='Pacific/Pago_Pago'", [])
        .unwrap();
    let current = call(&f, &s, &a, "GET", "/finance/accounts", None);
    assert_eq!(current.body["reference"]["time_zone"], "Pacific/Pago_Pago");
    assert!(
        current.body["reference"]["today"].as_str().unwrap()
            < p["reference"]["today"].as_str().unwrap()
    );
    assert_eq!(post(&f, &s, &a, &request).body, done.body);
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
    assert_eq!(
        restored.count("SELECT count(*) FROM hub_settings WHERE time_zone='Pacific/Pago_Pago'"),
        1
    );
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
