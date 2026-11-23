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
