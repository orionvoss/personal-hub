use super::*;
fn command(
    f: &Fixture,
    s: &Server,
    h: &Path,
    key: &str,
    id: &str,
    version: i64,
    operation: Value,
) -> Response {
    call(
        f,
        s,
        h,
        "POST",
        "/finance/commands",
        Some(&json!({"request_id":key,"id":id,"base_version":version,"operation":operation})),
    )
}
fn save(
    f: &Fixture,
    s: &Server,
    h: &Path,
    key: &str,
    id: &str,
    version: i64,
    data: Value,
) -> Response {
    command(f, s, h, key, id, version, json!({"type":"put","data":data}))
}
fn account(name: &str, cs: &[(&str, &str, &str, &str)]) -> Value {
    json!({"type":"account","name":name,"currencies":cs.iter().map(|(id,currency,initial,start)|json!({"id":id,"currency":currency,"initial":initial,"start_date":start})).collect::<Vec<_>>()})
}
fn transaction(
    kind: &str,
    date: &str,
    from: Option<(&str, &str)>,
    to: Option<(&str, &str)>,
) -> Value {
    let leg = |l: Option<(&str, &str)>| {
        l.map(|(endpoint, amount)| json!({"endpoint":endpoint,"amount":amount}))
    };
    json!({"type":"transaction","kind":kind,"date":date,"minute":"12:34","from":leg(from),"to":leg(to),"category":"food","note":"private note","included_in_budget":true})
}
fn seed(f: &Fixture, s: &Server, a: &Path) {
    let r = save(
        f,
        s,
        a,
        "account",
        "wallet",
        0,
        account(
            "wallet",
            &[
                ("cny", "CNY", "100", "2026-10-01"),
                ("usd", "USD", "0", "2026-10-01"),
            ],
        ),
    );
    assert_eq!(r.status, 200, "{}", r.body);
    let r = save(
        f,
        s,
        a,
        "account2",
        "bank",
        0,
        account("bank", &[("bank-cny", "CNY", "0", "2026-10-01")]),
    );
    assert_eq!(r.status, 200, "{}", r.body);
}
fn balance(f: &Fixture, s: &Server, a: &Path, id: &str) -> Value {
    let r = call(f, s, a, "GET", "/finance/accounts", None);
    assert_eq!(r.status, 200, "{}", r.body);
    r.body["balances"][id]["exact"].clone()
}
fn removed(f: &Fixture, s: &Server, a: &Path, key: &str, id: &str, v: i64) -> Response {
    command(f, s, a, key, id, v, json!({"type":"delete"}))
}
#[allow(clippy::too_many_arguments)] // Domain fixture: reuse the common process/HTTP support.
fn adjust(
    f: &Fixture,
    s: &Server,
    a: &Path,
    key: &str,
    id: &str,
    version: i64,
    expected: &str,
    target: &str,
    account_version: i64,
) -> Response {
    command(
        f,
        s,
        a,
        key,
        id,
        version,
        json!({"type":"adjust","endpoint":"cny","account_version":account_version,"expected_balance":expected,"target_balance":target,"date":"2026-10-04","minute":"18:59","note":"adjust"}),
    )
}
#[test]
fn finance_four_types_edit_delete_budget_and_precise_storage() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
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
    let b = f.directory.path().join("backup");
    backup_ok(&f, "create", &f.db, Some(&b));
    backup_ok(&f, "check", &b, None);
    s.stop();
}
#[test]
fn finance_adjustment_zero_stale_settings_sign_and_edit_are_atomic() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    seed(&f, &s, &a);
    let before = f.count("SELECT count(*) FROM sync_changes");
    let zero = adjust(&f, &s, &a, "zero", "none", 0, "100", "100", 1);
    assert_eq!(zero.status, 200, "{}", zero.body);
    assert_eq!(zero.body["unchanged"], true);
    assert_eq!(before, f.count("SELECT count(*) FROM sync_changes"));
    assert_eq!(
        f.count("SELECT count(*) FROM finance_entries WHERE id='none'"),
        0
    );
    assert_eq!(
        adjust(&f, &s, &a, "up", "adj", 0, "100", "105", 1).status,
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
    assert_eq!(removed(&f, &s, &a, "delete", "adj", 2).status, 200);
    assert_eq!(balance(&f, &s, &a, "cny"), "100");
    assert_eq!(
        adjust(&f, &s, &a, "zero", "none", 0, "100", "100", 1).body,
        zero.body
    );
    assert_eq!(
        adjust(&f, &s, &a, "move-create", "move-adj", 0, "100", "105", 1).status,
        200
    );
    let moved = command(
        &f,
        &s,
        &a,
        "move-adjustment",
        "move-adj",
        1,
        json!({"type":"adjust","endpoint":"usd","account_version":1,"expected_balance":"0","target_balance":"2","date":"2026-10-04","minute":"12:00","note":"moved"}),
    );
    assert_eq!(moved.status, 200, "{}", moved.body);
    assert_eq!(balance(&f, &s, &a, "cny"), "100");
    assert_eq!(balance(&f, &s, &a, "usd"), "2");
    let zero_edit = command(
        &f,
        &s,
        &a,
        "zero-edit",
        "move-adj",
        2,
        json!({"type":"adjust","endpoint":"usd","account_version":1,"expected_balance":"2","target_balance":"0","date":"2026-10-04","minute":"12:00","note":"clear"}),
    );
    assert_eq!(zero_edit.status, 200, "{}", zero_edit.body);
    assert_eq!(zero_edit.body["finance"]["deleted"], true);
    let b = f.directory.path().join("backup");
    backup_ok(&f, "create", &f.db, Some(&b));
    backup_ok(&f, "check", &b, None);
    s.stop();
}
#[test]
fn finance_dates_endpoints_identity_and_historical_overflow_reject_without_partial_writes() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut cmd = f.command();
    cmd.env("TZ", "Pacific/Honolulu");
    let mut s = Server::start_command(&f, cmd);
    seed(&f, &s, &a);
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
    let before = f.rows("SELECT json_array(id,version,data) FROM finance_entries ORDER BY id");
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
        before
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
    s.stop();
}
#[path = "finance_bills.rs"]
mod bills;
#[path = "finance_queries.rs"]
mod queries;
#[path = "finance_recovery.rs"]
mod recovery;
