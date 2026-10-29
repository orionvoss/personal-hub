use super::*;

#[test]
fn finance_bills_auth_revocation_generation_protocol_before_path_query_or_body() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    let generation = f.generation();
    for (method, path, body) in [
        ("GET", "/finance/bill-periods?status=bad", None),
        ("GET", "/finance/bills/bad%FF/periods/bad", None),
        ("POST", "/finance/commands", Some("not-json")),
    ] {
        assert_eq!(
            request_headers(
                &f,
                &s.address,
                None,
                method,
                path,
                body,
                (Some(&"0".repeat(64)), Some("7"))
            )
            .status,
            401
        );
        assert_eq!(
            request_headers(
                &f,
                &s.address,
                Some(&a),
                method,
                path,
                body,
                (Some(&"0".repeat(64)), Some("7"))
            )
            .body["error"],
            "sync_generation_mismatch"
        );
        assert_eq!(
            request_headers(
                &f,
                &s.address,
                Some(&a),
                method,
                path,
                body,
                (Some(&generation), Some("7"))
            )
            .body["error"],
            "sync_protocol_upgrade_required"
        );
    }
    assert!(f.admin(&["device", "revoke", "A"]).status.success());
    assert_eq!(
        request_headers(
            &f,
            &s.address,
            Some(&a),
            "GET",
            "/finance/bill-periods",
            None,
            (Some(&generation), Some("8"))
        )
        .status,
        401
    );
    s.stop();
}
