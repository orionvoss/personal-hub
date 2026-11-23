use super::*;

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
