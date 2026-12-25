use super::*;

pub(super) fn seed_bills(f: &Fixture, s: &Server, a: &Path) {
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

pub(super) fn terms(day: u32, kind: &str, amount: &str) -> Value {
    json!({"name":"monthly","day":day,"kind":kind,"currency":"CNY","endpoint":"cny","amount":amount,"category":"rent","note":"planned","included_in_budget":true})
}

pub(super) fn create(
    f: &Fixture,
    s: &Server,
    a: &Path,
    id: &str,
    month: &str,
    terms: Value,
) -> Response {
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

pub(super) fn period(f: &Fixture, s: &Server, a: &Path, id: &str, month: &str) -> Response {
    call(
        f,
        s,
        a,
        "GET",
        &format!("/finance/bills/{id}/periods/{month}"),
        None,
    )
}

pub(super) fn confirmation(p: &Value, key: &str, amount: &str, date: &str) -> Value {
    let d = &p["period"];
    let kind = d["terms"]["kind"].as_str().unwrap();
    json!({"request_id":key,"id":d["id"],"base_version":0,"operation":{"type":"confirm_bill","plan_id":d["plan_id"],"plan_version":d["plan_version"],"month":d["month"],"account_version":1,
        "transaction":{"kind":kind,"date":date,"minute":"23:59","from":if kind=="expense" {Some(json!({"endpoint":"cny","amount":amount}))}else{None},"to":if kind=="income" {Some(json!({"endpoint":"cny","amount":amount}))}else{None},"category":"actual","note":"confirmed","included_in_budget":true}}})
}

pub(super) fn post(f: &Fixture, s: &Server, a: &Path, body: &Value) -> Response {
    call(f, s, a, "POST", "/finance/commands", Some(body))
}

pub(super) fn first(f: &Fixture, s: &Server, a: &Path, id: &str) -> Value {
    let r = period(f, s, a, id, "2024-01");
    assert_eq!(r.status, 200, "{}", r.body);
    r.body
}

pub(super) fn db_state(f: &Fixture) -> Vec<Vec<String>> {
    sql_snapshot(
        &f.connection(),
        &[
            "SELECT json_array(id,kind,version,deleted,data,created_at,updated_at) FROM finance_entries ORDER BY id",
            "SELECT json_array(transaction_id,endpoint_id,date,delta) FROM finance_postings ORDER BY transaction_id,endpoint_id",
            "SELECT json_array(id,account_id,currency) FROM finance_endpoints ORDER BY id",
            "SELECT json_array(sequence,finance_data) FROM object_changes ORDER BY sequence",
            "SELECT json_array(receipt_namespace,request_id,request_json,response_status,response_json,reference_sequence,as_of) FROM finance_requests ORDER BY receipt_namespace,request_id",
            "SELECT json_array(name,seq) FROM sqlite_sequence ORDER BY name",
        ],
    )
}

#[test]
fn finance_bills_reads_edits_skip_end_delete_and_linked_transactions() {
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

    assert_eq!(
        create(&f, &s, &a, "one", "2024-01", terms(31, "expense", "1")).status,
        200
    );
    let old_one = first(&f, &s, &a, "one");
    let current = &today[..7];
    let next = (chrono::NaiveDate::parse_from_str(&format!("{current}-01"), "%Y-%m-%d").unwrap()
        + chrono::Months::new(1))
    .format("%Y-%m")
    .to_string();
    let before_edit = period(&f, &s, &a, "one", current).body;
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
    assert_eq!(old_one["period"]["id"], now["period"]["id"]);
    assert_eq!(now["period"]["terms"]["amount"], "1");
    assert_eq!(
        period(&f, &s, &a, "one", current).body["period"]["terms"],
        before_edit["period"]["terms"]
    );
    let future = period(&f, &s, &a, "one", &next);
    assert_eq!(future.body["period"]["terms"]["amount"], "0.00000001");
    assert_eq!(future.body["period"]["terms"]["kind"], "income");
    assert_eq!(
        post(&f, &s, &a, &confirmation(&old_one, "stale", "1", today)).body["error"],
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

    assert_eq!(
        create(&f, &s, &a, "skip-end", "2024-01", terms(1, "expense", "1")).status,
        200
    );
    let p_skip = first(&f, &s, &a, "skip-end");
    let d = &p_skip["period"];
    let skip = command(
        &f,
        &s,
        &a,
        "skip",
        d["id"].as_str().unwrap(),
        0,
        json!({"type":"skip_bill","plan_id":"skip-end","plan_version":1,"month":"2024-01"}),
    );
    assert_eq!(skip.status, 200, "{}", skip.body);
    assert_eq!(
        removed(&f, &s, &a, "remove-period", d["id"].as_str().unwrap(), 1).body["error"],
        "bill_period_immutable"
    );
    let p_two = period(&f, &s, &a, "skip-end", "2024-02").body;
    assert_eq!(
        post(&f, &s, &a, &confirmation(&p_two, "confirm", "1", today)).status,
        200
    );
    assert_eq!(
        command(&f, &s, &a, "end", "skip-end", 1, json!({"type":"end_bill"})).status,
        200
    );
    assert_eq!(period(&f, &s, &a, "skip-end", "9999-12").status, 404);
    assert_eq!(period(&f, &s, &a, "skip-end", "2024-03").status, 200);
    assert_eq!(
        command(
            &f,
            &s,
            &a,
            "no-resume",
            "skip-end",
            2,
            json!({"type":"edit_bill","terms":terms(2,"expense","2"),"end_date":null})
        )
        .body["error"],
        "bill_ended"
    );
    assert_eq!(
        removed(&f, &s, &a, "delete-plan", "skip-end", 2).status,
        200
    );
    assert_eq!(period(&f, &s, &a, "skip-end", "2024-03").status, 404);
    assert_eq!(
        period(&f, &s, &a, "skip-end", "2024-01").body["period"]["status"],
        "skipped"
    );
    assert_eq!(
        period(&f, &s, &a, "skip-end", "2024-02").body["period"]["status"],
        "confirmed"
    );
    assert_eq!(balance(&f, &s, &a, "cny"), "98");
    let records = call(
        &f,
        &s,
        &a,
        "GET",
        "/finance/bill-periods?status=processed&plan_id=skip-end",
        None,
    );
    assert_eq!(records.body["periods"].as_array().unwrap().len(), 2);

    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "link-acct",
            "link-acct",
            0,
            account(
                "link-acct",
                &[
                    ("link-cny", "CNY", "100", "0001-01-01"),
                    ("link-usd", "USD", "0", "0001-01-01")
                ]
            )
        )
        .status,
        200
    );
    let mut link_terms = terms(31, "expense", "10");
    link_terms["endpoint"] = json!("link-cny");
    create(&f, &s, &a, "linked", "2024-01", link_terms);
    let p_link = first(&f, &s, &a, "linked");
    let mut request = confirmation(&p_link, "confirm-link", "0.00000001", today);
    request["operation"]["transaction"]["from"]["endpoint"] = json!("link-cny");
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
    let view = period(&f, &s, &a, "linked", "2024-01");
    assert_eq!(view.body["period"]["transaction"]["data"]["kind"], "income");
    assert_eq!(
        view.body["period"]["finance"]["data"]["handling"]["actual"]["from"]["amount"],
        "0.00000001"
    );
    assert_eq!(removed(&f, &s, &a, "delete-tx", id, 2).status, 200);
    assert_eq!(
        period(&f, &s, &a, "linked", "2024-01").body["period"]["status"],
        "transaction_deleted"
    );
    let mut retry = request;
    retry["request_id"] = json!("second");
    assert_eq!(post(&f, &s, &a, &retry).status, 409);
    assert_eq!(
        f.count("SELECT count(*) FROM finance_entries WHERE kind='transaction'"),
        3
    );
    // Restore must use the old account configuration at confirmation time.
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "later-opening",
            "link-acct",
            1,
            account(
                "later",
                &[
                    ("link-cny", "CNY", "-3", "9999-01-01"),
                    ("link-usd", "USD", "0", "9999-01-01")
                ]
            )
        )
        .status,
        200
    );
    let backup = f.directory.path().join("link");
    backup_ok(&f, "create", &f.db, Some(&backup));
    backup_ok(&f, "check", &backup, None);
    check_pruned_backup(&f);
    s.stop();
}

#[test]
fn finance_bills_confirmation_race_restart_and_account_guards() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut cmd = f.command();
    cmd.env("TZ", "Pacific/Honolulu");
    let mut s = Server::start_command(&f, cmd);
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
    let mut terminal = Terminal::new(&f, &s, b.clone());
    terminal.sync(&f, &s);
    assert!(terminal.state.values().any(|x| x["kind"] == "bill_plan"));
    assert!(terminal.state.values().any(|x| x["kind"] == "bill_period"));

    assert_eq!(
        create(&f, &s, &a, "race", "2024-01", terms(31, "expense", "1")).status,
        200
    );
    let race_p = first(&f, &s, &a, "race");
    let body = confirmation(&race_p, "race", "+0000.004000000", today);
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
    assert_eq!(
        command(&f, &s, &a, "end", "race", 1, json!({"type":"end_bill"})).status,
        200
    );
    let noop = command(&f, &s, &a, "no-op", "race", 2, json!({"type":"end_bill"}));
    assert_eq!(noop.body["unchanged"], true);
    assert_eq!(noop.body["changes"], json!([]));
    s.stop();
    let mut cmd = f.command();
    cmd.env("TZ", "Pacific/Honolulu");
    let mut s = Server::start_command(&f, cmd);
    assert_eq!(post(&f, &s, header, &request).body, winner.body);
    assert_eq!(post(&f, &s, loser_header, &failed).body, loser.body);
    assert_eq!(
        command(&f, &s, &a, "no-op", "race", 2, json!({"type":"end_bill"})).body,
        noop.body
    );

    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "temp-acct",
            "temp",
            0,
            account(
                "temp",
                &[
                    ("rm-cny", "CNY", "100", "0001-01-01"),
                    ("rm-usd", "USD", "0", "0001-01-01")
                ]
            )
        )
        .status,
        200
    );
    let mut rm_terms = terms(1, "income", "1");
    rm_terms["endpoint"] = json!("rm-cny");
    create(&f, &s, &a, "one", "2024-01", rm_terms);
    let p = first(&f, &s, &a, "one");
    let mut request = confirmation(&p, "stale", "1", today);
    request["operation"]["transaction"]["to"]["endpoint"] = json!("rm-cny");
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "settings",
            "temp",
            1,
            account(
                "changed",
                &[
                    ("rm-cny", "CNY", "92233720368.54775807", "0001-01-01"),
                    ("rm-usd", "USD", "0", "0001-01-01")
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
    let mut guard = request.clone();
    guard["request_id"] = json!("overflow");
    guard["operation"]["account_version"] = json!(2);
    assert_eq!(post(&f, &s, &a, &guard).body["error"], "balance_overflow");
    guard["request_id"] = json!("currency");
    guard["operation"]["transaction"]["to"]["endpoint"] = json!("rm-usd");
    assert_eq!(
        post(&f, &s, &a, &guard).body["error"],
        "bill_currency_mismatch"
    );
    assert_eq!(removed(&f, &s, &a, "remove-temp", "temp", 2).status, 200);
    guard["request_id"] = json!("missing");
    guard["operation"]["transaction"]["to"]["endpoint"] = json!("rm-cny");
    assert_eq!(
        post(&f, &s, &a, &guard).body["error"],
        "finance_endpoint_missing"
    );
    let view = first(&f, &s, &a, "one");
    assert_eq!(view["period"]["default_endpoint_valid"], false);
    guard["request_id"] = json!("explicit-other");
    guard["operation"]["transaction"]["to"]["endpoint"] = json!("bank-cny");
    guard["operation"]["account_version"] = json!(1);
    assert_eq!(post(&f, &s, &a, &guard).status, 200);
    assert_eq!(
        f.count("SELECT count(*) FROM finance_entries WHERE kind='transaction'"),
        6
    );
    s.stop();
}
