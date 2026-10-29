use super::*;
fn seed_bills(f: &Fixture, s: &Server, a: &Path) {
    for (id, cs) in [
        (
            "wallet",
            vec![
                ("cny", "CNY", "100", "0001-01-01"),
                ("usd", "USD", "0", "0001-01-01"),
            ],
        ),
        ("bank", vec![("bank-cny", "CNY", "0", "0001-01-01")]),
    ] {
        let r = save(f, s, a, id, id, 0, account(id, &cs));
        assert_eq!(r.status, 200, "{}", r.body);
    }
}
fn terms(day: u32, kind: &str, amount: &str) -> Value {
    json!({"name":"monthly","day":day,"kind":kind,"currency":"CNY","endpoint":"cny","amount":amount,"category":"rent","note":"planned","included_in_budget":true})
}
fn create(f: &Fixture, s: &Server, a: &Path, id: &str, month: &str, terms: Value) -> Response {
    command(
        f,
        s,
        a,
        id,
        id,
        0,
        json!({"type":"create_bill","start_month":month,"terms":terms,"end_date":null}),
    )
}
fn period(f: &Fixture, s: &Server, a: &Path, id: &str, month: &str) -> Response {
    call(
        f,
        s,
        a,
        "GET",
        &format!("/finance/bills/{id}/periods/{month}"),
        None,
    )
}
fn confirmation(p: &Value, key: &str, amount: &str, date: &str) -> Value {
    let d = &p["period"];
    let kind = d["terms"]["kind"].as_str().unwrap();
    json!({"request_id":key,"id":d["id"],"base_version":0,"operation":{"type":"confirm_bill","plan_id":d["plan_id"],"plan_version":d["plan_version"],"month":d["month"],"account_version":1,
        "transaction":{"kind":kind,"date":date,"minute":"23:59","from":if kind=="expense" {Some(json!({"endpoint":"cny","amount":amount}))}else{None},"to":if kind=="income" {Some(json!({"endpoint":"cny","amount":amount}))}else{None},"category":"actual","note":"confirmed","included_in_budget":true}}})
}
fn post(f: &Fixture, s: &Server, a: &Path, body: &Value) -> Response {
    call(f, s, a, "POST", "/finance/commands", Some(body))
}
fn first(f: &Fixture, s: &Server, a: &Path, id: &str) -> Value {
    let r = period(f, s, a, id, "2024-01");
    assert_eq!(r.status, 200, "{}", r.body);
    r.body
}
fn db_state(f: &Fixture) -> Vec<Vec<String>> {
    sql_snapshot(
        &f.connection(),
        &[
            "SELECT json_array(id,kind,version,deleted,data,created_at,updated_at) FROM finance_entries ORDER BY id",
            "SELECT json_array(transaction_id,endpoint_id,date,delta) FROM finance_postings ORDER BY transaction_id,endpoint_id",
            "SELECT json_array(id,account_id,currency) FROM finance_endpoints ORDER BY id",
            "SELECT json_array(sequence,finance_data) FROM sync_changes ORDER BY sequence",
            "SELECT json_array(device_id,request_id,request_json,response_status,response_json,reference_sequence,as_of) FROM finance_requests ORDER BY device_id,request_id",
            "SELECT json_array(name,seq) FROM sqlite_sequence ORDER BY name",
        ],
    )
}
#[test]
fn finance_bills_plan_reads_refresh_start_restart_never_post_or_consume_budget() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    seed_bills(&f, &s, &a);
    assert_eq!(
        create(
            &f,
            &s,
            &a,
            "old",
            "0001-01",
            terms(31, "expense", "0.00000001")
        )
        .status,
        200
    );
    assert_eq!(
        create(&f, &s, &a, "future", "9999-12", terms(31, "income", "1")).status,
        200
    );
    let before = db_state(&f);
    for _ in 0..3 {
        for path in [
            "/finance/bills",
            "/finance/bill-periods",
            "/finance/bill-periods?status=future",
            "/finance/bill-periods?status=overdue&limit=1",
            "/finance/month?month=2026-10",
        ] {
            assert_eq!(call(&f, &s, &a, "GET", path, None).status, 200, "{path}");
        }
    }
    assert_eq!(db_state(&f), before);
    s.stop();
    let mut s = Server::start(&f);
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "GET",
            "/finance/bill-periods?status=pending",
            None
        )
        .body["periods"][0]["month"],
        "0001-01"
    );
    assert_eq!(db_state(&f), before);
    let p = period(&f, &s, &a, "future", "9999-12");
    assert_eq!(p.status, 200);
    let today = p.body["reference"]["today"].as_str().unwrap();
    assert_eq!(
        post(&f, &s, &a, &confirmation(&p.body, "early", "1", today)).body["error"],
        "bill_not_due"
    );
    let old = first(&f, &s, &a, "old");
    assert_eq!(
        post(
            &f,
            &s,
            &a,
            &confirmation(&old, "future-date", "1", "9999-12-31")
        )
        .body["error"],
        "future_finance_date"
    );
    assert_eq!(f.count("SELECT count(*) FROM finance_postings"), 0);
    s.stop();
}
#[test]
fn finance_bills_exact_manual_confirmation_income_expense_and_budget_matrix() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    seed_bills(&f, &s, &a);
    let reference = call(&f, &s, &a, "GET", "/finance/accounts", None).body;
    let today = reference["reference"]["today"].as_str().unwrap();
    let month = &today[..7];
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "budget",
            "budget",
            0,
            json!({"type":"budget","month":month,"currency":"CNY","limit":"0.01"})
        )
        .status,
        200
    );
    for (id, kind, flag) in [
        ("out", "expense", true),
        ("excluded", "expense", false),
        ("in", "income", true),
        ("in-excluded", "income", false),
    ] {
        assert_eq!(
            create(&f, &s, &a, id, "2024-01", terms(31, kind, "100")).status,
            200
        );
        let p = first(&f, &s, &a, id);
        let mut body = confirmation(&p, &format!("confirm-{id}"), "0.00400001", today);
        body["operation"]["transaction"]["included_in_budget"] = json!(flag);
        let result = post(&f, &s, &a, &body);
        assert_eq!(result.status, 200, "{}", result.body);
        assert_eq!(result.body["changes"].as_array().unwrap().len(), 2);
        let seq = result.body["reference_sequence"].as_i64().unwrap();
        assert_eq!(result.body["changes"][0]["sequence"], seq + 1);
        assert_eq!(result.body["changes"][1]["sequence"], seq + 2);
        assert_eq!(result.body["finance"]["data"]["terms"]["amount"], "100");
        assert_eq!(
            result.body["finance"]["data"]["handling"]["actual"]["from"]
                .get("amount")
                .or_else(
                    || result.body["finance"]["data"]["handling"]["actual"]["to"].get("amount")
                )
                .unwrap(),
            "0.00400001"
        );
    }
    assert_eq!(balance(&f, &s, &a, "cny"), "100");
    let m = call(
        &f,
        &s,
        &a,
        "GET",
        &format!("/finance/month?month={month}"),
        None,
    );
    let c = &m.body["currencies"][0];
    assert_eq!(c["income"]["exact"], "0.00800002");
    assert_eq!(c["expense"]["exact"], "0.00800002");
    assert_eq!(c["budget_used"]["exact"], "0.00400001");
    assert_eq!(c["expense"]["display"], "0.01");
    let mut terminal = Terminal::new(&f, &s, b);
    terminal.sync(&f, &s);
    assert!(terminal.state.values().any(|x| x["kind"] == "bill_plan"));
    assert!(terminal.state.values().any(|x| x["kind"] == "bill_period"));
    let backup = f.directory.path().join("exact");
    backup_ok(&f, "create", &f.db, Some(&backup));
    backup_ok(&f, "check", &backup, None);
    s.stop();
}
#[test]
fn finance_bills_same_key_semantics_dual_device_competition_and_new_process_receipts() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    seed_bills(&f, &s, &a);
    assert_eq!(
        create(&f, &s, &a, "one", "2024-01", terms(31, "expense", "1")).status,
        200
    );
    let p = first(&f, &s, &a, "one");
    let today = p["reference"]["today"].as_str().unwrap();
    let body = confirmation(&p, "race", "+0000.004000000", today);
    let mut other = body.clone();
    other["request_id"] = json!("race-b");
    let (x, y) = thread::scope(|scope| {
        let x = scope.spawn(|| post(&f, &s, &a, &body));
        let y = scope.spawn(|| post(&f, &s, &b, &other));
        (x.join().unwrap(), y.join().unwrap())
    });
    assert_eq!(
        [x.status, y.status]
            .into_iter()
            .filter(|v| *v == 200)
            .count(),
        1
    );
    assert_eq!(
        f.count("SELECT count(*) FROM finance_entries WHERE kind='transaction'"),
        1
    );
    assert_eq!(
        f.count("SELECT count(*) FROM finance_entries WHERE kind='bill_period'"),
        1
    );
    let (winner, loser, header, loser_header, request, failed) = if x.status == 200 {
        (x, y, &a, &b, body, other)
    } else {
        (y, x, &b, &a, other, body)
    };
    let mut same = request.clone();
    same["operation"]["transaction"]["from"]["amount"] = json!("0.004");
    assert_eq!(post(&f, &s, header, &same).body, winner.body);
    same["operation"]["transaction"]["from"]["amount"] = json!("0.005");
    assert_eq!(
        post(&f, &s, header, &same).body["error"],
        "idempotency_key_reused"
    );
    let end = command(&f, &s, &a, "end", "one", 1, json!({"type":"end_bill"}));
    assert_eq!(end.status, 200);
    let noop = command(&f, &s, &a, "no-op", "one", 2, json!({"type":"end_bill"}));
    assert_eq!(noop.body["unchanged"], true);
    assert_eq!(noop.body["changes"], json!([]));
    s.stop();
    let mut s = Server::start(&f);
    assert_eq!(post(&f, &s, header, &request).body, winner.body);
    assert_eq!(post(&f, &s, loser_header, &failed).body, loser.body);
    assert_eq!(
        command(&f, &s, &a, "no-op", "one", 2, json!({"type":"end_bill"})).body,
        noop.body
    );
    let backup = f.directory.path().join("race");
    backup_ok(&f, "create", &f.db, Some(&backup));
    s.stop();
}
#[test]
fn finance_bills_edit_effective_next_month_preserves_past_current_and_first_month() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    seed_bills(&f, &s, &a);
    assert_eq!(
        create(&f, &s, &a, "one", "2024-01", terms(31, "expense", "1")).status,
        200
    );
    let old = first(&f, &s, &a, "one");
    let today = old["reference"]["today"].as_str().unwrap();
    let current = &today[..7];
    let next = (chrono::NaiveDate::parse_from_str(&format!("{current}-01"), "%Y-%m-%d").unwrap()
        + chrono::Months::new(1))
    .format("%Y-%m")
    .to_string();
    let before = period(&f, &s, &a, "one", current).body;
    assert_eq!(
        command(
            &f,
            &s,
            &a,
            "edit",
            "one",
            1,
            json!({"type":"edit_bill","terms":terms(5,"income","0.00000001"),"end_date":null})
        )
        .status,
        200
    );
    let now = first(&f, &s, &a, "one");
    assert_eq!(old["period"]["id"], now["period"]["id"]);
    assert_eq!(now["period"]["terms"]["amount"], "1");
    assert_eq!(
        period(&f, &s, &a, "one", current).body["period"]["terms"],
        before["period"]["terms"]
    );
    let future = period(&f, &s, &a, "one", &next);
    assert_eq!(future.body["period"]["terms"]["amount"], "0.00000001");
    assert_eq!(future.body["period"]["terms"]["kind"], "income");
    assert_eq!(
        post(&f, &s, &a, &confirmation(&old, "stale", "1", today)).body["error"],
        "bill_rule_conflict"
    );
    assert_eq!(
        post(&f, &s, &a, &confirmation(&now, "fresh", "1", today)).status,
        200
    );
    assert_eq!(
        period(&f, &s, &a, "one", "2024-01").body["period"]["terms"]["day"],
        31
    );
    s.stop();
}
#[test]
fn finance_bills_skip_end_delete_keep_handled_history_and_transactions() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    seed_bills(&f, &s, &a);
    assert_eq!(
        create(&f, &s, &a, "one", "2024-01", terms(1, "expense", "1")).status,
        200
    );
    let p = first(&f, &s, &a, "one");
    let d = &p["period"];
    let skip = command(
        &f,
        &s,
        &a,
        "skip",
        d["id"].as_str().unwrap(),
        0,
        json!({"type":"skip_bill","plan_id":"one","plan_version":1,"month":"2024-01"}),
    );
    assert_eq!(skip.status, 200, "{}", skip.body);
    assert_eq!(
        removed(&f, &s, &a, "remove-period", d["id"].as_str().unwrap(), 1).body["error"],
        "bill_period_immutable"
    );
    let p = period(&f, &s, &a, "one", "2024-02").body;
    let today = p["reference"]["today"].as_str().unwrap();
    assert_eq!(
        post(&f, &s, &a, &confirmation(&p, "confirm", "1", today)).status,
        200
    );
    assert_eq!(
        command(&f, &s, &a, "end", "one", 1, json!({"type":"end_bill"})).status,
        200
    );
    assert_eq!(period(&f, &s, &a, "one", "9999-12").status, 404);
    assert_eq!(period(&f, &s, &a, "one", "2024-03").status, 200);
    assert_eq!(
        command(
            &f,
            &s,
            &a,
            "no-resume",
            "one",
            2,
            json!({"type":"edit_bill","terms":terms(2,"expense","2"),"end_date":null})
        )
        .body["error"],
        "bill_ended"
    );
    assert_eq!(removed(&f, &s, &a, "delete-plan", "one", 2).status, 200);
    assert_eq!(period(&f, &s, &a, "one", "2024-03").status, 404);
    assert_eq!(
        period(&f, &s, &a, "one", "2024-01").body["period"]["status"],
        "skipped"
    );
    assert_eq!(
        period(&f, &s, &a, "one", "2024-02").body["period"]["status"],
        "confirmed"
    );
    assert_eq!(balance(&f, &s, &a, "cny"), "99");
    let records = call(
        &f,
        &s,
        &a,
        "GET",
        "/finance/bill-periods?status=processed&plan_id=one",
        None,
    );
    assert_eq!(records.body["periods"].as_array().unwrap().len(), 2);
    let backup = f.directory.path().join("deleted");
    backup_ok(&f, "create", &f.db, Some(&backup));
    s.stop();
}
#[test]
fn finance_bills_linked_transaction_edits_deletion_never_reopen_period() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    seed_bills(&f, &s, &a);
    create(&f, &s, &a, "one", "2024-01", terms(31, "expense", "10"));
    let p = first(&f, &s, &a, "one");
    let today = p["reference"]["today"].as_str().unwrap();
    let request = confirmation(&p, "confirm", "0.00000001", today);
    let result = post(&f, &s, &a, &request);
    assert_eq!(result.status, 200, "{}", result.body);
    let id = result.body["finance"]["data"]["handling"]["transaction_id"]
        .as_str()
        .unwrap();
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "edit-tx",
            id,
            1,
            transaction("income", today, None, Some(("bank-cny", "2.00000001")))
        )
        .status,
        200
    );
    let view = period(&f, &s, &a, "one", "2024-01");
    assert_eq!(view.body["period"]["transaction"]["data"]["kind"], "income");
    assert_eq!(
        view.body["period"]["finance"]["data"]["handling"]["actual"]["from"]["amount"],
        "0.00000001"
    );
    assert_eq!(removed(&f, &s, &a, "delete-tx", id, 2).status, 200);
    assert_eq!(
        period(&f, &s, &a, "one", "2024-01").body["period"]["status"],
        "transaction_deleted"
    );
    let mut retry = request;
    retry["request_id"] = json!("second");
    assert_eq!(post(&f, &s, &a, &retry).status, 409);
    assert_eq!(
        f.count("SELECT count(*) FROM finance_entries WHERE kind='transaction'"),
        1
    );
    let backup = f.directory.path().join("link");
    // Restore must use the old account configuration at confirmation time.
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "later-opening",
            "wallet",
            1,
            account(
                "later",
                &[
                    ("cny", "CNY", "-3", "9999-01-01"),
                    ("usd", "USD", "0", "9999-01-01")
                ]
            )
        )
        .status,
        200
    );
    backup_ok(&f, "create", &f.db, Some(&backup));
    backup_ok(&f, "check", &backup, None);
    s.stop();
}
#[test]
fn finance_bills_account_versions_missing_endpoints_currency_and_balance_reject_atomically() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut cmd = f.command();
    cmd.env("TZ", "Pacific/Honolulu");
    let mut s = Server::start_command(&f, cmd);
    seed_bills(&f, &s, &a);
    create(&f, &s, &a, "one", "2024-01", terms(1, "income", "1"));
    let p = first(&f, &s, &a, "one");
    let today = p["reference"]["today"].as_str().unwrap();
    let request = confirmation(&p, "stale", "1", today);
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "settings",
            "wallet",
            1,
            account(
                "changed",
                &[
                    ("cny", "CNY", "92233720368.54775807", "0001-01-01"),
                    ("usd", "USD", "0", "0001-01-01")
                ]
            )
        )
        .status,
        200
    );
    assert_eq!(
        post(&f, &s, &a, &request).body["error"],
        "bill_account_conflict"
    );
    let mut body = request.clone();
    body["request_id"] = json!("overflow");
    body["operation"]["account_version"] = json!(2);
    assert_eq!(post(&f, &s, &a, &body).body["error"], "balance_overflow");
    body["request_id"] = json!("currency");
    body["operation"]["transaction"]["to"]["endpoint"] = json!("usd");
    assert_eq!(
        post(&f, &s, &a, &body).body["error"],
        "bill_currency_mismatch"
    );
    assert_eq!(
        removed(&f, &s, &a, "remove-wallet", "wallet", 2).status,
        200
    );
    body["request_id"] = json!("missing");
    body["operation"]["transaction"]["to"]["endpoint"] = json!("cny");
    assert_eq!(
        post(&f, &s, &a, &body).body["error"],
        "finance_endpoint_missing"
    );
    let view = first(&f, &s, &a, "one");
    assert_eq!(view["period"]["default_endpoint_valid"], false);
    body["request_id"] = json!("explicit-other");
    body["operation"]["transaction"]["to"]["endpoint"] = json!("bank-cny");
    body["operation"]["account_version"] = json!(1);
    assert_eq!(post(&f, &s, &a, &body).status, 200);
    assert_eq!(
        f.count("SELECT count(*) FROM finance_entries WHERE kind='transaction'"),
        1
    );
    s.stop();
}
#[test]
fn finance_bills_long_overdue_and_far_future_pages_have_stable_identity_and_refresh_guards() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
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
    for path in [
        "/finance/bill-periods?status=bad",
        "/finance/bill-periods?start_date=2024-02-30",
        "/finance/bill-periods?after_date=2024-01-01",
        "/finance/bill-periods?status=pending&status=due",
        "/finance/bills?limit=101",
    ] {
        assert_eq!(call(&f, &s, &a, "GET", path, None).status, 400, "{path}");
    }
    s.stop();
}
#[path = "finance_bills_recovery.rs"]
mod recovery;

#[test]
fn finance_bills_month_end_first_last_boundaries_and_read_only_query_limits() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    seed_bills(&f, &s, &a);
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
    let mut terminal = Terminal::new(&f, &s, a);
    terminal.sync(&f, &s);
    assert!(terminal.state.values().any(|s| s["id"] == "today"));
    s.stop();
}
#[test]
fn finance_bills_auth_revocation_generation_protocol_before_path_query_or_body() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    let generation = f.generation();
    for (method, path, body) in [
        ("GET", "/finance/bill-periods?status=bad", None),
        ("GET", "/finance/bills/bad%FF/periods/bad", None),
        ("POST", "/finance/commands", Some("not-json")),
    ] {
        assert_eq!(
            request_headers(
                &f,
                &s.address,
                None,
                method,
                path,
                body,
                (Some(&"0".repeat(64)), Some("7"))
            )
            .status,
            401
        );
        assert_eq!(
            request_headers(
                &f,
                &s.address,
                Some(&a),
                method,
                path,
                body,
                (Some(&"0".repeat(64)), Some("7"))
            )
            .body["error"],
            "sync_generation_mismatch"
        );
        assert_eq!(
            request_headers(
                &f,
                &s.address,
                Some(&a),
                method,
                path,
                body,
                (Some(&generation), Some("7"))
            )
            .body["error"],
            "sync_protocol_upgrade_required"
        );
    }
    assert!(f.admin(&["device", "revoke", "A"]).status.success());
    assert_eq!(
        request_headers(
            &f,
            &s.address,
            Some(&a),
            "GET",
            "/finance/bill-periods",
            None,
            (Some(&generation), Some("8"))
        )
        .status,
        401
    );
    s.stop();
}
