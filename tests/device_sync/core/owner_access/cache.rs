use super::*;

#[test]
fn owner_cached_auth_rollback_and_statement_context_rebinding() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let mut s = Server::start(&f);
    let login_a = key_login(&f, &s, &key, None, true);
    let login_b = key_login(&f, &s, &key, None, true);
    let a = program_header(&f, &login_a);
    let b = program_header(&f, &login_b);
    let a_id = login_a.body["client"]["id"].as_str().unwrap();
    let b_id = login_b.body["client"]["id"].as_str().unwrap();
    for header in [&a, &b, &a, &b] {
        assert_eq!(call(&f, &s, header, "GET", "/devices/me", None).status, 200);
    }
    // Pin the helper's generation before observing activity: otherwise its
    // discovery GET would legitimately commit last_seen before the failed POST.
    assert_eq!(pull(&f, &s, &a, 0, 1).status, 200);
    assert_eq!(pull(&f, &s, &b, 0, 1).status, 200);
    let prior = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
        - 5;
    f.connection()
        .execute(
            "UPDATE owner_sessions SET created_at=?1,last_seen=?1",
            [prior],
        )
        .unwrap();
    f.connection()
        .execute_batch(
            "CREATE TRIGGER auth_rollback_probe BEFORE INSERT ON sync_requests
         WHEN NEW.request_id='retry-after-auth-error'
         BEGIN SELECT RAISE(ABORT,'isolated auth rollback probe'); END;",
        )
        .unwrap();
    let mutation = put("retry-after-auth-error", "only-once", 0, "durable");
    assert_eq!(push(&f, &s, &a, &mutation).status, 500);
    let last_seen = |id: &str| -> i64 {
        f.connection()
            .query_row(
                "SELECT last_seen FROM owner_sessions WHERE client_id=?1",
                [id],
                |row| row.get(0),
            )
            .unwrap()
    };
    assert_eq!(
        last_seen(a_id),
        prior,
        "authentication update must roll back too"
    );
    assert_eq!(last_seen(b_id), prior);
    assert_eq!(f.count("SELECT count(*) FROM sync_records"), 0);
    assert_eq!(f.count("SELECT count(*) FROM sync_changes"), 0);
    assert_eq!(f.count("SELECT count(*) FROM sync_requests"), 0);
    assert_eq!(call(&f, &s, &b, "GET", "/devices/me", None).status, 200);
    assert!(last_seen(b_id) > prior);
    assert_eq!(
        last_seen(a_id),
        prior,
        "cached update must bind the current session"
    );
    f.connection()
        .execute_batch("DROP TRIGGER auth_rollback_probe")
        .unwrap();
    let committed = push(&f, &s, &a, &mutation);
    assert_eq!(committed.status, 200);
    assert!(last_seen(a_id) > prior);
    assert_eq!(push(&f, &s, &a, &mutation).body, committed.body);
    assert_eq!(f.count("SELECT count(*) FROM sync_records"), 1);
    assert_eq!(f.count("SELECT count(*) FROM sync_changes"), 1);
    assert_eq!(f.count("SELECT count(*) FROM sync_requests"), 1);

    let browser = key_login(&f, &s, &key, None, false);
    let cookie = cookie_header(&f, &browser, true, None);
    let first = call(&f, &s, &cookie, "POST", "/auth/client", Some(&Value::Null));
    let second = call(&f, &s, &cookie, "POST", "/auth/client", Some(&Value::Null));
    assert_eq!(first.status, 200);
    assert_eq!(second.status, 200);
    let ca = cookie_header(&f, &browser, true, Some(&first.body["client"]));
    let cb = cookie_header(&f, &browser, true, Some(&second.body["client"]));
    let program = key_login(&f, &s, &key, None, true);
    let bearer = program_header(&f, &program);
    assert_eq!(
        push(&f, &s, &bearer, &put("seed", "record", 0, "one")).status,
        200
    );
    assert_eq!(
        call(&f, &s, &ca, "POST", "/sync/ack", Some(&json!({"cursor":2}))).status,
        200
    );
    for _ in 0..5 {
        for (header, client, cursor) in [
            (&ca, &first.body["client"]["id"], 2),
            (&bearer, &program.body["client"]["id"], 0),
            (&cb, &second.body["client"]["id"], 0),
        ] {
            let response = call(&f, &s, header, "GET", "/devices/me", None);
            assert_eq!(response.status, 200);
            assert_eq!(&response.body["device_id"], client);
            assert_eq!(response.body["acknowledged_cursor"], cursor);
        }
    }
    let first_id = first.body["client"]["id"].as_str().unwrap();
    assert!(f.admin(&["device", "revoke", first_id]).status.success());
    assert_eq!(call(&f, &s, &ca, "GET", "/devices/me", None).status, 401);
    assert_eq!(call(&f, &s, &cb, "GET", "/devices/me", None).status, 200);
    assert_eq!(
        call(&f, &s, &bearer, "GET", "/devices/me", None).status,
        200
    );
    assert_eq!(
        call(&f, &s, &cb, "POST", "/auth/logout", Some(&json!({}))).status,
        200
    );
    assert_eq!(call(&f, &s, &cb, "GET", "/devices/me", None).status, 401);
    assert_eq!(
        call(&f, &s, &bearer, "GET", "/devices/me", None).status,
        200
    );
    let _rotated_key = owner_key(&f, "rotate");
    assert_eq!(
        call(&f, &s, &bearer, "GET", "/devices/me", None).status,
        401
    );
    s.stop();
}
