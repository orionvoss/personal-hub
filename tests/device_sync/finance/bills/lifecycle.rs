use super::*;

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
