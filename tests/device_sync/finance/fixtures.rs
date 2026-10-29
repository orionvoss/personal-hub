use super::super::*;
pub(super) fn command(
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
pub(super) fn save(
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
pub(super) fn account(name: &str, cs: &[(&str, &str, &str, &str)]) -> Value {
    json!({"type":"account","name":name,"currencies":cs.iter().map(|(id,currency,initial,start)|json!({"id":id,"currency":currency,"initial":initial,"start_date":start})).collect::<Vec<_>>()})
}
pub(super) fn transaction(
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
pub(super) fn seed(f: &Fixture, s: &Server, a: &Path) {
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
pub(super) fn balance(f: &Fixture, s: &Server, a: &Path, id: &str) -> Value {
    let r = call(f, s, a, "GET", "/finance/accounts", None);
    assert_eq!(r.status, 200, "{}", r.body);
    r.body["balances"][id]["exact"].clone()
}
pub(super) fn removed(f: &Fixture, s: &Server, a: &Path, key: &str, id: &str, v: i64) -> Response {
    command(f, s, a, key, id, v, json!({"type":"delete"}))
}
#[allow(clippy::too_many_arguments)] // Domain fixture: reuse the common process/HTTP support.
pub(super) fn adjust(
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
