use super::*;

#[test]
fn finance_versions_idempotency_permanent_delete_restart_and_all_type_baseline() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    seed(&f, &s, &a);
    let data = transaction("income", "2026-10-02", None, Some(("cny", "1.000000000")));
    let one = save(&f, &s, &a, "same", "one", 0, data.clone());
    assert_eq!(one.status, 200);
    let mut equivalent = data.clone();
    equivalent["to"]["amount"] = json!("+01");
    assert_eq!(
        save(&f, &s, &a, "same", "one", 0, equivalent).body,
        one.body
    );
    assert_eq!(
        save(&f, &s, &a, "same", "different", 0, data.clone()).body["error"],
        "idempotency_key_reused"
    );
    let (x, y) = thread::scope(|scope| {
        let x = scope.spawn(|| {
            save(
                &f,
                &s,
                &a,
                "race-a",
                "one",
                1,
                transaction("expense", "2026-10-02", Some(("cny", "2")), None),
            )
        });
        let y = scope.spawn(|| {
            save(
                &f,
                &s,
                &b,
                "race-b",
                "one",
                1,
                transaction("income", "2026-10-02", None, Some(("usd", "3"))),
            )
        });
        (x.join().unwrap(), y.join().unwrap())
    });
    assert!([x.status, y.status] == [200, 409] || [x.status, y.status] == [409, 200]);
    assert_eq!(removed(&f, &s, &a, "del", "one", 2).status, 200);
    assert_eq!(
        save(&f, &s, &a, "new-key", "one", 0, data).body["error"],
        "finance_deleted"
    );
    let rec = put("record", "record", 0, "retained");
    assert_eq!(push(&f, &s, &a, &rec).status, 200);
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            "/todos",
            Some(&json!({"request_id":"todo","id":"todo","base_version":0,"title":"todo"}))
        )
        .status,
        200
    );
    assert_eq!(call(&f,&s,&a,"POST","/events",Some(&json!({"request_id":"event","id":"event","base_version":0,"data":{"title":"event","time":{"type":"all_day","start_date":"2026-10-01","end_date":"2026-10-02"}}}))).status,200);
    assert_eq!(call(&f,&s,&a,"POST","/event-series",Some(&json!({"request_id":"series","id":"series","base_version":0,"data":{"title":"series","time":{"type":"all_day","start_date":"2026-10-01","end_date":"2026-10-02"}},"rule":{"frequency":"daily","interval":1,"weekdays":[],"ending":{"type":"count","count":2}}}))).status,200);
    let mut ta = Terminal::new(&f, &s, a.clone());
    let mut tb = Terminal::new(&f, &s, b.clone());
    ta.sync(&f, &s);
    tb.sync(&f, &s);
    assert_eq!(ta.state, tb.state);
    assert_eq!(ta.item("finance", "one")["deleted"], true);
    assert_eq!(
        ta.state
            .keys()
            .map(|(k, _)| k)
            .collect::<std::collections::HashSet<_>>()
            .len(),
        5
    );
    let pid = s.pid;
    s.stop();
    let mut s = Server::start(&f);
    assert_ne!(pid, s.pid);
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "same",
            "one",
            0,
            transaction("income", "2026-10-02", None, Some(("cny", "1")))
        )
        .body,
        one.body
    );
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "race-a",
            "one",
            1,
            transaction("expense", "2026-10-02", Some(("cny", "2")), None)
        )
        .body,
        x.body
    );
    let artifact = f.directory.path().join("all-types");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    let restored = restore_fixture(&artifact, "restored");
    let ra = restored.add("restored-A");
    let rb = restored.add("restored-B");
    let mut rs = Server::start(&restored);
    assert_ne!(restored.generation(), f.generation());
    assert_eq!(
        call(&restored, &rs, &a, "GET", "/finance/accounts", None).status,
        401
    );
    let denied = save(
        &restored,
        &rs,
        &ra,
        "blocked",
        "blocked",
        0,
        account("blocked", &[("blocked", "USD", "0", "2026-10-01")]),
    );
    assert_eq!(denied.body["error"], "baseline_required");
    let mut ca = Terminal::new(&restored, &rs, ra);
    let mut cb = Terminal::new(&restored, &rs, rb);
    ca.sync(&restored, &rs);
    cb.sync(&restored, &rs);
    assert_eq!(ca.state, ta.state);
    assert_eq!(ca.state, cb.state);
    assert_eq!(
        save(
            &restored,
            &rs,
            &ca.header,
            "new",
            "new",
            0,
            transaction("income", "2026-10-03", None, Some(("cny", "1")))
        )
        .status,
        200
    );
    rs.stop();
    s.stop();
}
#[test]
fn finance_eight_currencies_minimum_boundary_and_full_edit_matrix() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    let codes = ["CNY", "GBP", "USD", "EUR", "JPY", "HKD", "SGD", "AUD"];
    let cs: Vec<_> = codes
        .iter()
        .map(|code| (*code, *code, "0", "2026-10-01"))
        .collect();
    assert_eq!(
        save(&f, &s, &a, "a", "a", 0, account("eight", &cs)).status,
        200
    );
    for code in codes {
        assert_eq!(
            save(
                &f,
                &s,
                &a,
                code,
                code,
                0,
                transaction("expense", "2026-10-02", Some((code, "0.00000001")), None)
            )
            .status,
            200
        );
        assert_eq!(balance(&f, &s, &a, code), "-0.00000001");
    }
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "min",
            "min",
            0,
            account(
                "min",
                &[("min-ep", "USD", "-92233720368.54775808", "2026-10-01")]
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
            "min-bad",
            "min-bad",
            0,
            transaction(
                "expense",
                "2026-10-02",
                Some(("min-ep", "0.00000001")),
                None
            )
        )
        .body["error"],
        "balance_overflow"
    );
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "minimum",
            "min-in",
            0,
            transaction("income", "2026-10-02", None, Some(("min-ep", "0.00000001")))
        )
        .status,
        200
    );
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "move",
            "CNY",
            1,
            transaction("expense", "2026-10-03", Some(("USD", "1")), None)
        )
        .status,
        200
    );
    assert_eq!(balance(&f, &s, &a, "CNY"), "0");
    assert_eq!(balance(&f, &s, &a, "USD"), "-1.00000001");
    assert_eq!(
        save(
            &f,
            &s,
            &a,
            "type",
            "CNY",
            2,
            transaction(
                "transfer",
                "2026-10-04",
                Some(("USD", "2")),
                Some(("CNY", "10"))
            )
        )
        .status,
        200
    );
    assert_eq!(balance(&f, &s, &a, "USD"), "-2.00000001");
    assert_eq!(balance(&f, &s, &a, "CNY"), "10");
    assert_eq!(removed(&f, &s, &a, "del", "CNY", 3).status, 200);
    assert_eq!(balance(&f, &s, &a, "USD"), "-0.00000001");
    assert_eq!(balance(&f, &s, &a, "CNY"), "0");
    s.stop();
}
