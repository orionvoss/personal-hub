use super::*;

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
    s.stop();
}
