use super::*;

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
