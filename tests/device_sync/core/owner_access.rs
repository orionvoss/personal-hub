use super::*;
#[test]
fn owner_account_initialization_cookie_csrf_independent_contexts_logout_and_expiry() {
    let f = Fixture::new();
    let mut s = Server::start(&f);
    assert_eq!(account_login(&f, &s, None, false).status, 401);
    for path in ["/init", "/owner", "/devices/register"] {
        assert_eq!(
            request(&f, &s.address, None, "POST", path, Some(&json!({}))).status,
            404
        );
    }
    initialize_owner(&f);
    assert!(
        !password_command(
            &f,
            &["owner", "init", "intruder", "--password-stdin"],
            OWNER_PASSWORD
        )
        .status
        .success()
    );
    let login = account_login(&f, &s, None, false);
    assert_eq!(login.status, 200);
    assert!(login.body.get("session_token").is_none());
    let headers = login.headers.to_ascii_lowercase();
    assert!(
        headers.contains("httponly")
            && headers.contains("samesite=strict")
            && headers.contains("path=/")
    );
    let without_csrf = cookie_header(&f, &login, false, None);
    assert_eq!(
        call(&f, &s, &without_csrf, "GET", "/auth/session", None).status,
        200
    );
    assert_eq!(
        call(&f, &s, &without_csrf, "GET", "/devices/me", None).status,
        401
    );
    let cookie = cookie_header(&f, &login, true, None);
    let time = call(&f, &s, &cookie, "POST", "/auth/client", Some(&Value::Null));
    let finance = call(&f, &s, &cookie, "POST", "/auth/client", Some(&Value::Null));
    assert_eq!(time.status, 200);
    assert_eq!(finance.status, 200);
    assert_ne!(time.body["client"]["id"], finance.body["client"]["id"]);
    let incorrect_proof = json!({"id":time.body["client"]["id"],"secret":"0".repeat(64)});
    let unavailable = call(
        &f,
        &s,
        &cookie,
        "POST",
        "/auth/client",
        Some(&incorrect_proof),
    );
    assert_eq!(unavailable.status, 409);
    assert_eq!(unavailable.body["error"], "client_context_unavailable");
    let unavailable = account_login(&f, &s, Some(incorrect_proof.clone()), true);
    assert_eq!(unavailable.status, 409);
    assert_eq!(unavailable.body["error"], "client_context_unavailable");
    let incorrect = cookie_header(&f, &login, true, Some(&incorrect_proof));
    assert_eq!(
        call(&f, &s, &incorrect, "GET", "/devices/me", None).status,
        401
    );
    let a = cookie_header(&f, &login, true, Some(&time.body["client"]));
    let b = cookie_header(&f, &login, true, Some(&finance.body["client"]));
    assert_ne!(
        call(&f, &s, &a, "GET", "/devices/me", None).body["device_id"],
        call(&f, &s, &b, "GET", "/devices/me", None).body["device_id"]
    );
    assert_eq!(
        push(&f, &s, &a, &put("one", "one", 0, "shared owner data")).status,
        200
    );
    assert_eq!(
        pull(&f, &s, &b, 0, 1).body["changes"][0]["record"]["content"],
        "shared owner data"
    );
    assert_eq!(
        call(&f, &s, &a, "POST", "/sync/ack", Some(&json!({"cursor":1}))).status,
        200
    );
    assert_eq!(
        call(&f, &s, &b, "GET", "/devices/me", None).body["acknowledged_cursor"],
        0
    );
    assert_eq!(
        call(&f, &s, &cookie, "POST", "/auth/logout", Some(&json!({}))).status,
        200
    );
    assert_eq!(pull(&f, &s, &a, 0, 1).status, 401);
    let relogin = account_login(&f, &s, None, false);
    let cookie2 = cookie_header(&f, &relogin, true, None);
    let resumed = call(
        &f,
        &s,
        &cookie2,
        "POST",
        "/auth/client",
        Some(&time.body["client"]),
    );
    assert_eq!(resumed.status, 200);
    let a2 = cookie_header(&f, &relogin, true, Some(&time.body["client"]));
    assert_eq!(
        call(&f, &s, &a2, "GET", "/devices/me", None).body["acknowledged_cursor"],
        1
    );
    assert_eq!(
        push(&f, &s, &a2, &put("one", "one", 0, "shared owner data")).status,
        200
    );
    assert_eq!(f.count("SELECT count(*) FROM sync_records"), 1);
    f.connection()
        .execute_batch("UPDATE owner_sessions SET created_at=1,last_seen=2,expires_at=3")
        .unwrap();
    assert_eq!(call(&f, &s, &a2, "GET", "/devices/me", None).status, 401);
    assert_eq!(f.count("SELECT max(sequence) FROM sync_changes"), 1);
    s.stop();
}
#[test]
fn owner_login_rejects_old_credentials_cross_site_wrong_password_and_limits_attempts() {
    let f = Fixture::new();
    initialize_owner(&f);
    let mut s = Server::start(&f);
    let bad = f.header(
        "cross-site.headers",
        "X-Personal-Hub-Login: 1\nOrigin: https://attacker.invalid\n",
    );
    assert_eq!(
        call(
            &f,
            &s,
            &bad,
            "POST",
            "/auth/login",
            Some(&json!({"username":"owner","password":OWNER_PASSWORD}))
        )
        .status,
        401
    );
    let old = f.header(
        "old.header",
        &format!("Authorization: Bearer phub1.legacy.{}\n", "0".repeat(64)),
    );
    assert_eq!(call(&f, &s, &old, "GET", "/devices/me", None).status, 401);
    assert!(
        !f.admin(&["device", "add", "old", "unused.header"])
            .status
            .success()
    );
    let login_header = f.header("login.headers", "X-Personal-Hub-Login: 1\n");
    assert_eq!(
        call(
            &f,
            &s,
            &login_header,
            "POST",
            "/auth/login",
            Some(&json!({"username":"owner","password":"wrong"}))
        )
        .status,
        401
    );
    assert_eq!(f.count("SELECT count(*) FROM owner_sessions"), 0);
    f.connection()
        .execute(
            "UPDATE owner_login_limit SET attempts=30,window_start=unixepoch()",
            [],
        )
        .unwrap();
    assert_eq!(account_login(&f, &s, None, true).status, 429);
    assert_eq!(f.count("SELECT count(*) FROM owner_sessions"), 0);
    assert!(
        password_command(
            &f,
            &["owner", "reset-password", "owner", "--password-stdin"],
            OWNER_PASSWORD
        )
        .status
        .success()
    );
    let login = account_login(&f, &s, None, true);
    let a = program_header(&f, &login);
    assert_eq!(call(&f, &s, &a, "GET", "/devices/me", None).status, 200);
    assert!(f.admin(&["owner", "revoke-all"]).status.success());
    assert_eq!(call(&f, &s, &a, "GET", "/devices/me", None).status, 401);
    let resumed = account_login(&f, &s, Some(login.body["client"].clone()), true);
    let b = program_header(&f, &resumed);
    assert_eq!(
        call(&f, &s, &b, "GET", "/devices/me", None).body["device_id"],
        login.body["client"]["id"]
    );
    s.stop();
}
