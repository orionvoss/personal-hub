use super::*;

#[test]
fn owner_key_initialization_cookie_csrf_independent_contexts_logout_and_expiry() {
    let f = Fixture::new();
    let non_terminal = f.admin(&["owner", "init"]);
    assert!(!non_terminal.status.success());
    assert!(non_terminal.stdout.is_empty());
    assert!(!f.db.exists());
    let mut s = Server::start(&f);
    assert_eq!(key_login(&f, &s, WRONG_KEY, None, false).status, 401);
    for path in ["/init", "/owner", "/devices/register"] {
        assert_eq!(
            request(&f, &s.address, None, "POST", path, Some(&json!({}))).status,
            404
        );
    }
    let key = owner_key(&f, "init");
    assert_ne!(key, WRONG_KEY);
    assert!(!owner_terminal(&f, "init").status.success());
    let stored: Vec<u8> = f
        .connection()
        .query_row("SELECT verifier FROM owner_access", [], |r| r.get(0))
        .unwrap();
    let credential = auth_key(&key);
    assert!(stored.as_slice() == Sha256::digest(credential.as_bytes()).as_slice());
    assert!(stored.as_slice() != Sha256::digest(key.as_bytes()).as_slice());
    let marker = f.header("login-marker.headers", "X-Personal-Hub-Login: 1\n");
    for (body, expected) in [
        (json!({"access_key":key,"program":true}), 400),
        (json!({"auth_key":key,"program":true}), 401),
    ] {
        assert_eq!(
            call(&f, &s, &marker, "POST", "/auth/login", Some(&body)).status,
            expected
        );
    }
    assert_eq!(f.count("SELECT count(*) FROM owner_sessions"), 0);
    assert!(
        !fs::read(&f.db)
            .unwrap()
            .windows(key.len())
            .any(|bytes| bytes == key.as_bytes())
    );
    let login = key_login(&f, &s, &key, None, false);
    assert_eq!(login.status, 200);
    assert!(login.body.get("session_token").is_none());
    let headers = login.headers.to_ascii_lowercase();
    assert!(
        headers.contains("httponly")
            && headers.contains("samesite=strict")
            && headers.contains("path=/")
    );
    let without_csrf = cookie_header(&f, &login, false, None);
    let discovery = call(&f, &s, &without_csrf, "GET", "/auth/session", None);
    assert_eq!(discovery.status, 200);
    assert_eq!(discovery.body["high_watermark"], 0);
    assert_eq!(discovery.body["time_zone"], "Asia/Hong_Kong");
    assert_eq!(
        call(&f, &s, &without_csrf, "GET", "/devices/me", None).status,
        401
    );
    let cookie = cookie_header(&f, &login, true, None);
    for (zone, status) in [("Invalid/Zone", 400), ("Pacific/Auckland", 200)] {
        assert_eq!(
            call(
                &f,
                &s,
                &cookie,
                "POST",
                "/settings/time-zone",
                Some(&json!({"time_zone":zone}))
            )
            .status,
            status
        );
    }
    let updated = call(&f, &s, &without_csrf, "GET", "/auth/session", None);
    assert_eq!(updated.body["time_zone"], "Pacific/Auckland");
    assert_eq!(updated.body["high_watermark"], 0);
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
    let unavailable = key_login(&f, &s, &key, Some(incorrect_proof.clone()), true);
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
    let relogin = key_login(&f, &s, &key, None, false);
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
    assert!(!fs::read_to_string(&s.log).unwrap().contains(&key));

    for (i, headers) in [
        "X-Personal-Hub-Login: 1\nOrigin: https://attacker.invalid\n",
        "X-Personal-Hub-Login: 1\nOrigin: http://127.0.0.1:1\n",
        "X-Personal-Hub-Login: 1\n",
    ]
    .into_iter()
    .enumerate()
    {
        let bad = f.header(&format!("cross-origin-{i}.headers"), headers);
        assert_eq!(
            call(
                &f,
                &s,
                &bad,
                "POST",
                "/auth/login",
                Some(&json!({"auth_key":auth_key(&key)}))
            )
            .status,
            401
        );
    }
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
    let sessions_before = f.count("SELECT count(*) FROM owner_sessions");
    let login_header = f.header("login.headers", "X-Personal-Hub-Login: 1\n");
    assert_eq!(
        call(
            &f,
            &s,
            &login_header,
            "POST",
            "/auth/login",
            Some(&json!({"auth_key":auth_key(WRONG_KEY),"program":true}))
        )
        .status,
        401
    );
    assert_eq!(
        f.count("SELECT count(*) FROM owner_sessions"),
        sessions_before
    );
    f.connection()
        .execute(
            "UPDATE owner_login_limit SET attempts=30,window_start=unixepoch()",
            [],
        )
        .unwrap();
    assert_eq!(key_login(&f, &s, &key, None, true).status, 429);
    assert_eq!(
        f.count("SELECT count(*) FROM owner_sessions"),
        sessions_before
    );
    let rotated = owner_key(&f, "rotate");
    assert_ne!(key, rotated);
    assert_eq!(key_login(&f, &s, &key, None, true).status, 401);
    let login = key_login(&f, &s, &rotated, None, true);
    let p1 = program_header(&f, &login);
    assert_eq!(call(&f, &s, &p1, "GET", "/devices/me", None).status, 200);
    assert!(f.admin(&["owner", "revoke-all"]).status.success());
    assert_eq!(call(&f, &s, &p1, "GET", "/devices/me", None).status, 401);
    let resumed = key_login(&f, &s, &rotated, Some(login.body["client"].clone()), true);
    let p2 = program_header(&f, &resumed);
    assert_eq!(
        call(&f, &s, &p2, "GET", "/devices/me", None).body["device_id"],
        login.body["client"]["id"]
    );
    s.stop();
}

#[test]
fn schema_thirteen_conversion_refuses_to_modify_the_previous_generation() {
    let mut f = Fixture::new();
    let key = owner_key(&f, "init");
    let mut old = Server::start(&f);
    let session = key_login(&f, &old, &key, None, true);
    let header = program_header(&f, &session);
    let body = put("applied", "entry", 0, "retained data");
    let receipt = push(&f, &old, &header, &body);
    assert_eq!(receipt.status, 200);
    let competing = put("conflict", "entry", 0, "retained candidate");
    let conflict = push(&f, &old, &header, &competing);
    assert_eq!(conflict.status, 409);
    assert_eq!(
        call(
            &f,
            &old,
            &header,
            "POST",
            "/sync/ack",
            Some(&json!({"cursor":1}))
        )
        .status,
        200
    );
    old.stop();

    let old_path = f.directory.path().join("old-schema14.sqlite3");
    schema_fourteen_copy(&f, &old_path);
    f.db = old_path;
    // The exact migration-13 table and still-live phub2 sessions model the old database.
    let original_table = include_str!("../../../migrations/0013_owner_sessions_conflicts.sql")
        .split("CREATE TABLE owner_login_limit")
        .next()
        .unwrap();
    let mut c = f.connection();
    let tx = c.transaction().unwrap();
    tx.execute_batch("DROP TABLE owner_access").unwrap();
    tx.execute_batch(original_table).unwrap();
    tx.execute(
        "INSERT INTO owner_account VALUES(1,'old-owner',zeroblob(16),zeroblob(32),1)",
        [],
    )
    .unwrap();
    tx.pragma_update(None, "user_version", 13).unwrap();
    tx.commit().unwrap();
    c.close().unwrap();
    let retained = f.snapshot();
    let candidates =
        f.rows("SELECT json_array(id,request_json,local_json,remote_json) FROM sync_conflicts");
    assert_eq!(candidates.len(), 1);

    let original = fs::read(&f.db).unwrap();
    assert!(!owner_terminal(&f, "convert").status.success());
    assert_eq!(f.count("PRAGMA user_version"), 13);
    assert_eq!(fs::read(&f.db).unwrap(), original);
    assert_eq!(f.snapshot(), retained);
    assert_eq!(
        f.rows("SELECT json_array(id,request_json,local_json,remote_json) FROM sync_conflicts"),
        candidates
    );
}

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
        - 305;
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

#[test]
fn read_requests_throttle_last_seen_refresh_and_honor_revocation() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let mut s = Server::start(&f);
    let login = key_login(&f, &s, &key, None, true);
    let h = program_header(&f, &login);
    let client_id = login.body["client"]["id"].as_str().unwrap();

    // Warm up client generation header so test requests hit the server directly.
    assert_eq!(call(&f, &s, &h, "GET", "/devices/me", None).status, 200);

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let within_window = now - 60;
    f.connection()
        .execute(
            "UPDATE owner_sessions SET created_at=?1,last_seen=?1 WHERE client_id=?2",
            rusqlite::params![within_window, client_id],
        )
        .unwrap();
    for path in [
        "/devices/me",
        "/todos",
        "/search?kind=todo",
        "/vault/status",
    ] {
        assert_eq!(call(&f, &s, &h, "GET", path, None).status, 200, "{path}");
    }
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
        last_seen(client_id),
        within_window,
        "GETs within 300s must not refresh last_seen"
    );

    let expired_window = now - 305;
    f.connection()
        .execute(
            "UPDATE owner_sessions SET created_at=?1,last_seen=?1 WHERE client_id=?2",
            rusqlite::params![expired_window, client_id],
        )
        .unwrap();
    assert_eq!(call(&f, &s, &h, "GET", "/devices/me", None).status, 200);
    assert!(
        last_seen(client_id) > expired_window,
        "GET after 300s must refresh last_seen"
    );

    f.connection()
        .execute(
            "UPDATE owner_sessions SET created_at=?1,last_seen=?1 WHERE client_id=?2",
            rusqlite::params![expired_window, client_id],
        )
        .unwrap();
    f.connection()
        .execute_batch(
            "CREATE TRIGGER read_throttle_rollback_probe BEFORE INSERT ON sync_requests
         WHEN NEW.request_id='rollback-after-305'
         BEGIN SELECT RAISE(ABORT,'isolated rollback probe'); END;",
        )
        .unwrap();
    assert_eq!(
        push(&f, &s, &h, &put("rollback-after-305", "rb-entry", 0, "v1")).status,
        500
    );
    assert_eq!(
        last_seen(client_id),
        expired_window,
        "failed write must roll back last_seen too"
    );
    f.connection()
        .execute_batch("DROP TRIGGER read_throttle_rollback_probe")
        .unwrap();

    // Revoking via logout immediately rejects subsequent read requests.
    assert_eq!(
        call(&f, &s, &h, "POST", "/auth/logout", Some(&json!({}))).status,
        200
    );
    for path in ["/devices/me", "/todos", "/search?kind=todo"] {
        assert_eq!(call(&f, &s, &h, "GET", path, None).status, 401, "{path}");
    }

    // Revoking via CLI also immediately rejects subsequent read requests.
    let login2 = key_login(&f, &s, &key, None, true);
    let h2 = program_header(&f, &login2);
    assert_eq!(call(&f, &s, &h2, "GET", "/devices/me", None).status, 200);
    assert!(f.admin(&["owner", "revoke-all"]).status.success());
    for path in ["/devices/me", "/todos", "/search?kind=todo"] {
        assert_eq!(call(&f, &s, &h2, "GET", path, None).status, 401, "{path}");
    }
    s.stop();
}

#[test]
fn browser_invitation_is_atomic_and_independently_revocable() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let mut s = Server::start(&f);
    for path in [
        "/",
        "/login",
        "/finance",
        "/mail",
        "/calendar",
        "/materials",
        "/vault",
        "/probe",
        "/assets/shared/access.js",
        "/service-worker.js",
    ] {
        let r = request(&f, &s.address, None, "GET", path, None);
        assert_eq!(r.status, 404);
        assert_eq!(r.bytes, b"Not Found");
    }
    let h = f.header(
        "origin",
        &format!("Origin: http://{}\nX-Personal-Hub-Login: 1\n", s.address),
    );
    let login = json!({"auth_key":auth_key(&key)});
    assert_eq!(
        call(&f, &s, &h, "POST", "/auth/login", Some(&login)).status,
        404
    );
    let issue = || {
        let output = f.admin(&["entry", "invite"]);
        assert!(output.status.success());
        Value::String(
            String::from_utf8(output.stdout)
                .unwrap()
                .trim()
                .split_once('#')
                .unwrap()
                .1
                .to_owned(),
        )
    };
    let redeem = |v: &Value| call(&f, &s, &h, "POST", "/invite", Some(v));
    // Old 64-char hex invite secrets are rejected; new invites are 22-char Base64URL.
    assert_eq!(redeem(&Value::String("a".repeat(64))).status, 404);
    let expired = issue();
    assert_eq!(expired.as_str().unwrap().len(), 22);
    f.connection()
        .execute("UPDATE browser_entries SET expires_at=0", [])
        .unwrap();
    assert_eq!(redeem(&expired).status, 404);
    let invite = issue();
    assert_eq!(invite.as_str().unwrap().len(), 22);
    assert_eq!(call(&f, &s, &h, "GET", "/invite", None).status, 404);
    let mut results = thread::scope(|scope| {
        let other = scope.spawn(|| redeem(&invite));
        [redeem(&invite), other.join().unwrap()]
    });
    results.sort_by_key(|r| r.status);
    assert_eq!([results[0].status, results[1].status], [204, 404]);
    assert_eq!(redeem(&invite).status, 404);
    let browser = |r: &Response, name: &str| {
        let cookie = r
            .headers
            .lines()
            .find(|l| l.starts_with("set-cookie: "))
            .unwrap();
        for flag in ["HttpOnly", "Secure", "SameSite=Lax", "Path=/"] {
            assert!(cookie.contains(flag));
        }
        assert!(cookie.contains("Max-Age=15552000"));
        f.header(
            name,
            &format!(
                "Cookie: {}\n",
                cookie
                    .split_once(": ")
                    .unwrap()
                    .1
                    .split(';')
                    .next()
                    .unwrap()
            ),
        )
    };
    let first = browser(&results[0], "first");
    let id = f.count("SELECT id FROM browser_entries");
    let entry_expires = |entry_id: i64| -> i64 {
        f.connection()
            .query_row(
                "SELECT expires_at FROM browser_entries WHERE id=?1",
                [entry_id],
                |r| r.get(0),
            )
            .unwrap()
    };
    let now_ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let initial_exp = entry_expires(id);
    assert!((initial_exp - (now_ts + 180 * 86400)).abs() < 60);

    // >= 90 days remaining: login and authenticated requests do not write DB or resend entry cookie.
    let first_login_hdr = f.header(
        "first-login",
        &format!(
            "{}Origin: http://{}\nX-Personal-Hub-Login: 1\n",
            fs::read_to_string(&first).unwrap(),
            s.address
        ),
    );
    let first_logged = call(
        &f,
        &s,
        &first_login_hdr,
        "POST",
        "/auth/login",
        Some(&login),
    );
    assert_eq!(first_logged.status, 200);
    assert!(
        !first_logged
            .headers
            .to_ascii_lowercase()
            .contains("__host-phub_entry="),
        "entry cookie must not be resent when >=90d remain"
    );
    assert_eq!(entry_expires(id), initial_exp);
    let first_session_cookie = first_logged
        .headers
        .lines()
        .find_map(|l| {
            l.split_once(':')
                .filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
                .map(|(_, v)| v.trim().split(';').next().unwrap().to_owned())
        })
        .unwrap();
    let first_session = f.header(
        "first-session",
        &format!(
            "Cookie: {first_session_cookie}; {}\nX-Personal-Hub-CSRF: {}\n",
            fs::read_to_string(&first)
                .unwrap()
                .trim()
                .strip_prefix("Cookie: ")
                .unwrap(),
            first_logged.body["csrf"].as_str().unwrap()
        ),
    );
    let stable_check = call(&f, &s, &first_session, "GET", "/auth/session", None);
    assert_eq!(stable_check.status, 200);
    assert!(
        !stable_check
            .headers
            .to_ascii_lowercase()
            .contains("__host-phub_entry=")
    );
    assert_eq!(entry_expires(id), initial_exp);

    // < 90 days remaining: unauthenticated /login does NOT renew, confirmed auth request DOES renew.
    let near_expiry = now_ts + 60 * 86400;
    f.connection()
        .execute(
            "UPDATE browser_entries SET expires_at=?1 WHERE id=?2",
            rusqlite::params![near_expiry, id],
        )
        .unwrap();
    let login_page = request(&f, &s.address, Some(&first), "GET", "/login", None);
    assert_eq!(login_page.status, 200);
    assert!(
        !login_page
            .headers
            .to_ascii_lowercase()
            .contains("__host-phub_entry=")
    );
    assert_eq!(entry_expires(id), near_expiry);

    let renewed_check = call(&f, &s, &first_session, "GET", "/auth/session", None);
    assert_eq!(renewed_check.status, 200);
    assert!(
        renewed_check
            .headers
            .to_ascii_lowercase()
            .contains("__host-phub_entry=")
    );
    assert!(renewed_check.headers.contains("Max-Age=15552000"));
    assert!((entry_expires(id) - (now_ts + 180 * 86400)).abs() < 60);

    // < 90 days remaining on login itself renews entry and sends session cookie first, entry second.
    f.connection()
        .execute(
            "UPDATE browser_entries SET expires_at=?1 WHERE id=?2",
            rusqlite::params![near_expiry, id],
        )
        .unwrap();
    // Logout with < 90 days left does NOT renew entry and retains entry authorization.
    let logout_resp = call(
        &f,
        &s,
        &first_session,
        "POST",
        "/auth/logout",
        Some(&json!({})),
    );
    assert_eq!(logout_resp.status, 200);
    assert!(
        !logout_resp
            .headers
            .to_ascii_lowercase()
            .contains("__host-phub_entry="),
        "logout must not resend or renew entry cookie"
    );
    assert_eq!(entry_expires(id), near_expiry);
    assert_eq!(
        request(&f, &s.address, Some(&first), "GET", "/vault", None).status,
        303
    );
    let relog = call(
        &f,
        &s,
        &first_login_hdr,
        "POST",
        "/auth/login",
        Some(&login),
    );
    assert_eq!(relog.status, 200);
    let set_cookies: Vec<&str> = relog
        .headers
        .lines()
        .filter(|l| l.to_ascii_lowercase().starts_with("set-cookie:"))
        .collect();
    assert_eq!(set_cookies.len(), 2);
    assert!(
        set_cookies[0].contains("__Host-phub_session=") || set_cookies[0].contains("phub_session=")
    );
    assert!(set_cookies[1].contains("__Host-phub_entry="));
    assert!(set_cookies[1].contains("Max-Age=15552000"));
    assert!((entry_expires(id) - (now_ts + 180 * 86400)).abs() < 60);

    // Expired entry is denied and never auto-restored.
    f.connection()
        .execute(
            "UPDATE browser_entries SET expires_at=?1 WHERE id=?2",
            rusqlite::params![now_ts - 10, id],
        )
        .unwrap();
    let denied_expired = call(
        &f,
        &s,
        &first_login_hdr,
        "POST",
        "/auth/login",
        Some(&login),
    );
    assert_eq!(denied_expired.status, 404);
    assert!(
        denied_expired
            .headers
            .to_ascii_lowercase()
            .contains("x-entry-state: denied")
    );
    assert_eq!(entry_expires(id), now_ts - 10);
    // Restore expiry for remaining revocation assertions.
    f.connection()
        .execute(
            "UPDATE browser_entries SET expires_at=?1 WHERE id=?2",
            rusqlite::params![now_ts + 180 * 86400, id],
        )
        .unwrap();

    let second = browser(&redeem(&issue()), "second");
    let visit = |header: &Path| request(&f, &s.address, Some(header), "GET", "/vault", None).status;
    assert_eq!(visit(&first), 303);
    assert_eq!(
        call(&f, &s, &first, "GET", "/auth/session", None).status,
        401
    );
    assert!(
        f.admin(&["entry", "revoke", &id.to_string()])
            .status
            .success()
    );
    assert_eq!(visit(&first), 404);
    assert_eq!(visit(&second), 303);
    let logged = key_login(&f, &s, &key, None, false);
    let session = cookie_header(&f, &logged, false, None);
    assert_eq!(visit(&session), 200);
    let combined = fs::read_to_string(&session).unwrap();
    let swapped = f.header(
        "swapped",
        &format!(
            "{}; {}\n",
            combined.split_once(';').unwrap().0,
            fs::read_to_string(&second)
                .unwrap()
                .trim()
                .strip_prefix("Cookie: ")
                .unwrap()
        ),
    );
    assert_eq!(visit(&swapped), 303);
    assert_eq!(
        call(&f, &s, &swapped, "GET", "/auth/session", None).status,
        401
    );
    assert!(f.admin(&["entry", "revoke-all"]).status.success());
    assert_eq!(visit(&second), 404);
    assert_eq!(visit(&session), 404);
    assert_eq!(
        call(&f, &s, &session, "GET", "/auth/session", None).status,
        404
    );
    assert_eq!(redeem(&issue()).status, 204);
    s.stop();
}
