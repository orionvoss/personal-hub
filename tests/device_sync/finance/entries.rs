use super::*;

#[test]
fn finance_types_adjustments_limits_overflow_and_backup_are_atomic() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut cmd = f.command();
    cmd.env("TZ", "Pacific/Honolulu");
    let mut s = Server::start_command(&f, cmd);
    seed(&f, &s, &a);
    for (key, data) in [
        (
            "income",
            transaction("income", "2026-10-02", None, Some(("cny", "0.004"))),
        ),
        (
            "expense",
            transaction("expense", "2026-10-02", Some(("cny", "0.004")), None),
        ),
        (
            "transfer",
            transaction(
                "transfer",
                "2026-10-03",
                Some(("cny", "1.25")),
                Some(("bank-cny", "1.25000000")),
            ),
        ),
        (
            "fx",
            transaction(
                "transfer",
                "2026-10-03",
                Some(("cny", "7.8")),
                Some(("usd", "1")),
            ),
        ),
    ] {
        let r = save(&f, &s, &a, key, key, 0, data);
        assert_eq!(r.status, 200, "{}", r.body);
    }
    assert_eq!(balance(&f, &s, &a, "cny"), "90.95");
    assert_eq!(balance(&f, &s, &a, "usd"), "1");
    assert_eq!(
        adjust(&f, &s, &a, "adjust", "adjust", 0, "90.95", "95", 1).status,
        200
    );
    let b = save(
        &f,
        &s,
        &a,
        "budget",
        "budget",
        0,
        json!({"type":"budget","month":"2026-10","currency":"CNY","limit":"0.001"}),
    );
    assert_eq!(b.status, 200, "{}", b.body);
    let m = call(&f, &s, &a, "GET", "/finance/month?month=2026-10", None);
    assert_eq!(m.status, 200, "{}", m.body);
    let c = &m.body["currencies"][0];
    assert_eq!(c["income"]["exact"], "0.004");
    assert_eq!(c["expense"]["exact"], "0.004");
    assert_eq!(c["budget_used"]["exact"], "0.004");
    assert_eq!(c["remaining"]["exact"], "-0.003");
    let old_created =
        call(&f, &s, &a, "GET", "/finance/entries/expense", None).body["finance"]["created_at"]
            .clone();
    let mut data = transaction("income", "2026-10-04", None, Some(("usd", "0.00000001")));
    data["included_in_budget"] = json!(false);
    let r = save(&f, &s, &a, "edit", "expense", 1, data);
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["finance"]["created_at"], old_created);
    assert_eq!(balance(&f, &s, &a, "cny"), "95.004");
    assert_eq!(balance(&f, &s, &a, "usd"), "1.00000001");
    assert_eq!(removed(&f, &s, &a, "delete", "fx", 1).status, 200);
    assert_eq!(balance(&f, &s, &a, "cny"), "102.804");
    assert_eq!(balance(&f, &s, &a, "usd"), "0.00000001");
    assert_eq!(
        f.count("SELECT json_extract(data,'$.to.amount') FROM finance_entries WHERE id='expense'"),
        1
    );

    let before = f.count("SELECT count(*) FROM object_changes");
    let zero = adjust(&f, &s, &a, "zero", "none", 0, "102.804", "102.804", 1);
    assert_eq!(zero.status, 200, "{}", zero.body);
    assert_eq!(zero.body["unchanged"], true);
    assert_eq!(before, f.count("SELECT count(*) FROM object_changes"));
    assert_eq!(
        f.count("SELECT count(*) FROM finance_entries WHERE id='none'"),
        0
    );
    assert_eq!(
        adjust(&f, &s, &a, "up", "adj", 0, "102.804", "105", 1).status,
        200
    );
    assert_eq!(
        adjust(&f, &s, &a, "stale", "bad", 0, "100", "110", 1).body["error"],
        "stale_finance_balance"
    );
    assert_eq!(
        adjust(&f, &s, &a, "settings", "bad2", 0, "105", "110", 2).body["error"],
        "stale_finance_balance"
    );
    assert_eq!(
        adjust(&f, &s, &a, "down", "adj", 1, "105", "-1", 1).status,
        200
    );
    assert_eq!(balance(&f, &s, &a, "cny"), "-1");
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "convert",
            "adj",
            2,
            transaction("income", "2026-10-04", None, Some(("cny", "1")))
        )
        .body["error"],
        "use_finance_adjustment"
    );
    assert_eq!(removed(&f, &s, &a, "delete-adj", "adj", 2).status, 200);
    assert_eq!(balance(&f, &s, &a, "cny"), "102.804");
    assert_eq!(
        adjust(&f, &s, &a, "zero", "none", 0, "102.804", "102.804", 1).body,
        zero.body
    );
    assert_eq!(
        adjust(
            &f,
            &s,
            &a,
            "move-create",
            "move-adj",
            0,
            "102.804",
            "105",
            1
        )
        .status,
        200
    );
    let moved = command(
        &f,
        &s,
        &a,
        "move-adjustment",
        "move-adj",
        1,
        json!({"type":"adjust","endpoint":"usd","account_version":1,"expected_balance":"0.00000001","target_balance":"2","date":"2026-10-04","minute":"12:00","note":"moved"}),
    );
    assert_eq!(moved.status, 200, "{}", moved.body);
    assert_eq!(balance(&f, &s, &a, "cny"), "102.804");
    assert_eq!(balance(&f, &s, &a, "usd"), "2");
    let zero_edit = command(
        &f,
        &s,
        &a,
        "zero-edit",
        "move-adj",
        2,
        json!({"type":"adjust","endpoint":"usd","account_version":1,"expected_balance":"2","target_balance":"0.00000001","date":"2026-10-04","minute":"12:00","note":"clear"}),
    );
    assert_eq!(zero_edit.status, 200, "{}", zero_edit.body);
    assert_eq!(zero_edit.body["finance"]["deleted"], true);

    for (kind, date, from, to, code) in [
        (
            "income",
            "9999-12-31",
            None,
            Some(("cny", "1")),
            "future_finance_date",
        ),
        (
            "expense",
            "2026-09-30",
            Some(("cny", "1")),
            None,
            "before_finance_start",
        ),
        (
            "transfer",
            "2026-10-02",
            Some(("cny", "1")),
            Some(("bank-cny", "2")),
            "unequal_finance_transfer",
        ),
        (
            "income",
            "2026-10-02",
            None,
            Some(("missing", "1")),
            "finance_endpoint_missing",
        ),
    ] {
        let r = save(&f, &s, &a, code, code, 0, transaction(kind, date, from, to));
        assert_eq!(r.body["error"], code, "{}", r.body);
    }
    let r = save(
        &f,
        &s,
        &a,
        "max-account",
        "max",
        0,
        account(
            "max",
            &[("max-cny", "CNY", "92233720368.54775807", "2026-10-01")],
        ),
    );
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "out",
            "out",
            0,
            transaction(
                "expense",
                "2026-10-02",
                Some(("max-cny", "92233720368.54775807")),
                None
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
            "in",
            "in",
            0,
            transaction(
                "income",
                "2026-10-03",
                None,
                Some(("max-cny", "92233720368.54775807"))
            )
        )
        .status,
        200
    );
    let rows_before = f.rows("SELECT json_array(id,version,data) FROM finance_entries ORDER BY id");
    let r = save(
        &f,
        &s,
        &a,
        "move",
        "in",
        1,
        transaction(
            "income",
            "2026-10-01",
            None,
            Some(("max-cny", "92233720368.54775807")),
        ),
    );
    assert_eq!(r.body["error"], "balance_overflow", "{}", r.body);
    assert_eq!(
        f.rows("SELECT json_array(id,version,data) FROM finance_entries ORDER BY id"),
        rows_before
    );
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "change-code",
            "max",
            1,
            account("max", &[("max-cny", "USD", "0", "2026-10-01")])
        )
        .body["error"],
        "finance_endpoint_identity"
    );
    assert_eq!(
        removed(&f, &s, &a, "delete-account", "max", 1).body["error"],
        "finance_account_referenced"
    );
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "late-start",
            "max",
            1,
            account("max", &[("max-cny", "CNY", "0", "2026-10-03")])
        )
        .body["error"],
        "before_finance_start"
    );
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "future-edit",
            "in",
            1,
            transaction("income", "9999-12-31", None, Some(("max-cny", "1")))
        )
        .body["error"],
        "future_finance_date"
    );
    let backup = f.directory.path().join("backup");
    backup_ok(&f, "create", &f.db, Some(&backup));
    backup_ok(&f, "check", &backup, None);
    s.stop();
}

#[test]
fn finance_filters_totals_pages_endpoints_and_query_limit() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    seed(&f, &s, &a);
    for i in 0..4 {
        let mut data = transaction(
            if i < 2 { "income" } else { "expense" },
            "2026-10-02",
            if i < 2 { None } else { Some(("cny", "0.004")) },
            if i < 2 { Some(("cny", "0.004")) } else { None },
        );
        data["note"] = json!(if i % 2 == 0 { "ONLY note" } else { "other" });
        data["included_in_budget"] = json!(i < 3);
        assert_eq!(
            save(&f, &s, &a, &format!("t{i}"), &format!("t{i}"), 0, data).status,
            200
        );
    }
    let fx = transaction(
        "transfer",
        "2026-10-02",
        Some(("cny", "8")),
        Some(("usd", "1.23")),
    );
    assert_eq!(save(&f, &s, &a, "fx", "fx", 0, fx).status, 200);
    assert_eq!(
        adjust(&f, &s, &a, "adj", "adj", 0, "92", "95", 1).status,
        200
    );
    let page = call(&f, &s, &a, "GET", "/finance/transactions?limit=1", None);
    assert_eq!(page.status, 200, "{}", page.body);
    assert_eq!(page.body["total"], 6);
    assert_eq!(page.body["transactions"].as_array().unwrap().len(), 1);
    assert_eq!(
        page.body["daily"][0]["currencies"][0]["income"]["exact"],
        "0.008"
    );
    assert_eq!(
        page.body["daily"][0]["currencies"][0]["expense"]["display"],
        "0.01"
    );
    let stamp = page.body["reference_sequence"].as_i64().unwrap();
    let second = call(
        &f,
        &s,
        &a,
        "GET",
        &format!("/finance/transactions?limit=1&offset=1&at_sequence={stamp}"),
        None,
    );
    assert_eq!(second.status, 200);
    assert_eq!(page.body["daily"], second.body["daily"]);
    let income = call(
        &f,
        &s,
        &a,
        "GET",
        "/finance/transactions?types=income",
        None,
    );
    assert_eq!(income.body["total"], 2);
    assert!(
        income.body["daily"][0]["currencies"][0]
            .get("expense")
            .is_none()
    );
    let expense = call(
        &f,
        &s,
        &a,
        "GET",
        "/finance/transactions?types=expense",
        None,
    );
    assert!(
        expense.body["daily"][0]["currencies"][0]
            .get("income")
            .is_none()
    );
    assert_eq!(
        call(&f, &s, &a, "GET", "/finance/transactions?types=none", None).body["total"],
        0
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "GET",
            "/finance/transactions?types=transfer,adjustment",
            None
        )
        .body["daily"],
        json!([])
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "GET",
            "/finance/transactions?currency=USD",
            None
        )
        .body["total"],
        6
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "GET",
            "/finance/transactions?currency=USD&exact_amount=1.23000000",
            None
        )
        .body["total"],
        1
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "GET",
            "/finance/transactions?account=wallet&types=transfer",
            None
        )
        .body["total"],
        1
    );
    assert_eq!(
        call(&f, &s, &a, "GET", "/finance/transactions?note=food", None).body["total"],
        0
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "GET",
            "/finance/transactions?note=only&types=income&category=food&currency=CNY&min_amount=0.004&max_amount=0.004&start_date=2026-10-02&end_date=2026-10-02",
            None
        )
        .body["total"],
        1
    );
    for query in [
        "start_date=2026-10-03&end_date=2026-10-02",
        "min_amount=2&max_amount=1&currency=CNY",
        "types=income,income",
        "types=invalid",
        "offset=1",
        "start_date=invalid",
        "note=%FF",
        "limit=101",
        "currency=USD&exact_amount=0.000000001",
        "min_amount=1",
        "note=a&note=b",
        "alien=1",
    ] {
        let r = call(
            &f,
            &s,
            &a,
            "GET",
            &format!("/finance/transactions?{query}"),
            None,
        );
        assert_eq!(r.status, 400, "{query}: {}", r.body);
    }
    let m = call(&f, &s, &a, "GET", "/finance/month?month=2026-10", None);
    assert_eq!(m.body["currencies"][0]["expense"]["exact"], "0.008");
    assert_eq!(m.body["currencies"][0]["budget_used"]["exact"], "0.004");
    assert_eq!(
        call(&f, &s, &a, "GET", "/finance/categories", None).body["categories"],
        json!(["food", "漏记补记"])
    );
    assert_eq!(
        save(
            &f,
            &s,
            &b,
            "other",
            "other",
            0,
            transaction("income", "2026-10-03", None, Some(("usd", "1")))
        )
        .status,
        200
    );
    let stale = call(
        &f,
        &s,
        &a,
        "GET",
        &format!("/finance/transactions?limit=1&offset=1&at_sequence={stamp}"),
        None,
    );
    assert_eq!(stale.body["error"], "finance_refresh_required");
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "GET",
            "/finance/transactions?limit=1&offset=0",
            None
        )
        .body["total"],
        7
    );

    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "future",
            "future",
            0,
            account("future", &[("ep", "CNY", "-1", "9999-01-01")])
        )
        .status,
        200
    );
    let r = call(&f, &s, &a, "GET", "/finance/accounts?limit=1", None);
    assert!(r.body["balances"]["ep"].is_null());
    let directory = call(
        &f,
        &s,
        &a,
        "GET",
        "/finance/accounts?limit=1&directory_only=true",
        None,
    );
    assert_eq!(directory.body["accounts"], r.body["accounts"]);
    assert_eq!(
        directory.body["reference_sequence"],
        r.body["reference_sequence"]
    );
    assert!(directory.body.get("balances").is_none());
    let entry = call(&f, &s, &a, "GET", "/finance/entries/future", None);
    assert_eq!(
        entry.body["reference"]["today"],
        r.body["reference"]["today"]
    );
    assert_eq!(removed(&f, &s, &a, "del", "future", 1).status, 200);
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "reuse",
            "other-acct",
            0,
            account("other", &[("ep", "USD", "0", "2026-10-01")])
        )
        .body["error"],
        "finance_endpoint_identity"
    );
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "revive",
            "future",
            0,
            account("revive", &[("new", "USD", "0", "2026-10-01")])
        )
        .body["error"],
        "finance_deleted"
    );

    let c = f.connection();
    let tx = c.unchecked_transaction().unwrap();
    tx.execute_batch(
        "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<100001)
 INSERT INTO finance_entries(id,kind,version,deleted,data,created_at,updated_at)
 SELECT 'limit-'||i,'transaction',1,0,json_object('type','transaction','kind','income','date','2026-10-01','minute','12:00','from',NULL,'to',json_object('endpoint','cny','amount',1),'category','limit','note','','included_in_budget',json('true')),'2026-10-01T00:00:00.000000000Z','2026-10-01T00:00:00.000000000Z' FROM n;",
    )
    .unwrap();
    tx.commit().unwrap();
    drop(c);
    for path in [
        "/finance/transactions",
        "/finance/transactions?note=no-match",
        "/finance/month?month=2026-10",
    ] {
        let r = call(&f, &s, &a, "GET", path, None);
        assert_eq!(r.body["error"], "finance_query_limit");
        assert!(r.body.get("daily").is_none());
    }
    assert_eq!(
        call(&f, &s, &a, "GET", "/finance/transactions?types=none", None).body["total"],
        0
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "GET",
            "/finance/transactions?start_date=2026-10-05&end_date=2026-10-05",
            None
        )
        .body["total"],
        0
    );
    s.stop();
}

#[test]
fn finance_aggregate_exceeds_i64_without_rounding_or_currency_mixing() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    for i in 0..2 {
        assert_eq!(
            save(
                &f,
                &s,
                &a,
                &format!("a{i}"),
                &format!("a{i}"),
                0,
                account("large", &[(&format!("ep{i}"), "CNY", "0", "2026-10-01")])
            )
            .status,
            200
        );
        assert_eq!(
            save(
                &f,
                &s,
                &a,
                &format!("t{i}"),
                &format!("t{i}"),
                0,
                transaction(
                    "income",
                    "2026-10-01",
                    None,
                    Some((&format!("ep{i}"), "92233720368.54775807"))
                )
            )
            .status,
            200
        );
    }
    let m = call(&f, &s, &a, "GET", "/finance/month?month=2026-10", None);
    assert_eq!(
        m.body["currencies"][0]["income"]["exact"],
        "184467440737.09551614"
    );
    assert_eq!(
        m.body["currencies"][0]["income"]["display"],
        "184467440737.10"
    );
    assert_eq!(m.body["currencies"][1]["income"]["exact"], "0");
    assert_eq!(
        f.count("SELECT json_extract(data,'$.to.amount') FROM finance_entries WHERE id='t0'"),
        i64::MAX
    );
    let p = call(
        &f,
        &s,
        &a,
        "GET",
        "/finance/transactions?exact_amount=92233720368.54775807&currency=CNY",
        None,
    );
    assert_eq!(p.body["total"], 2);
    s.stop();
}
