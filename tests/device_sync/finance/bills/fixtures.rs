use super::super::*;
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
            "SELECT json_array(sequence,finance_data) FROM sync_changes ORDER BY sequence",
            "SELECT json_array(device_id,request_id,request_json,response_status,response_json,reference_sequence,as_of) FROM finance_requests ORDER BY device_id,request_id",
            "SELECT json_array(name,seq) FROM sqlite_sequence ORDER BY name",
        ],
    )
}
