use super::*;

#[test]
fn finance_real_sql_failure_rolls_back_authority_projection_history_receipt_and_sequence() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    seed(&f, &s, &a);
    let snapshot = || {
        sql_snapshot(
            &f.connection(),
            &[
                "SELECT json_array(id,kind,version,deleted,data,created_at,updated_at) FROM finance_entries ORDER BY id",
                "SELECT json_array(id,account_id,currency) FROM finance_endpoints ORDER BY id",
                "SELECT json_array(transaction_id,endpoint_id,date,delta) FROM finance_postings ORDER BY transaction_id,endpoint_id",
                "SELECT json_array(sequence,finance_id,finance_data) FROM sync_changes ORDER BY sequence",
                "SELECT json_array(device_id,request_id,request_json,response_json) FROM finance_requests ORDER BY device_id,request_id",
                "SELECT json_array(name,seq) FROM sqlite_sequence ORDER BY name",
            ],
        )
    };
    let before = snapshot();
    f.connection().execute_batch("CREATE TRIGGER fail_finance BEFORE INSERT ON finance_requests WHEN NEW.request_id='fail' BEGIN SELECT RAISE(ABORT,'fixture'); END;").unwrap();
    let data = transaction(
        "transfer",
        "2026-10-03",
        Some(("cny", "1")),
        Some(("usd", "0.1")),
    );
    assert_eq!(
        save(&f, &s, &a, "fail", "fail", 0, data.clone()).status,
        500
    );
    assert_eq!(snapshot(), before);
    f.connection()
        .execute_batch("DROP TRIGGER fail_finance")
        .unwrap();
    assert_eq!(save(&f, &s, &a, "fail", "fail", 0, data).status, 200);
    assert_eq!(balance(&f, &s, &a, "cny"), "99");
    s.stop();
}
#[test]
fn finance_auth_generation_protocol_precedence_and_invalid_money_are_write_free() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    for (header, generation, protocol, expected) in [
        (None, None, None, "unauthorized"),
        (Some(a.as_path()), None, None, "sync_generation_required"),
        (
            Some(a.as_path()),
            Some("f".repeat(64)),
            Some("6"),
            "sync_generation_mismatch",
        ),
        (
            Some(a.as_path()),
            Some(f.generation()),
            Some("6"),
            "sync_protocol_upgrade_required",
        ),
    ] {
        let r = request_headers(
            &f,
            &s.address,
            header,
            "POST",
            "/finance/commands",
            Some("not json"),
            (generation.as_deref(), protocol),
        );
        assert_eq!(r.body["error"], expected);
    }
    seed(&f, &s, &a);
    for money in ["0", "-1", "92233720368.54775808", "0.000000001", "1e2"] {
        let r = save(
            &f,
            &s,
            &a,
            "bad",
            "bad",
            0,
            transaction("income", "2026-10-02", None, Some(("cny", money))),
        );
        assert_eq!(r.status, 400, "{money}: {}", r.body);
    }
    assert_eq!(
        f.count("SELECT count(*) FROM finance_requests WHERE request_id='bad'"),
        0
    );
    s.stop();
}
