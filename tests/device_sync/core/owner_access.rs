use super::*;
mod cache;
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
    assert!(stored.as_slice() == Sha256::digest(key.as_bytes()).as_slice());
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
    s.stop();
}
#[test]
fn owner_login_rejects_old_credentials_cross_site_wrong_key_and_limits_attempts() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let mut s = Server::start(&f);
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
                Some(&json!({"access_key":key}))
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
    let login_header = f.header("login.headers", "X-Personal-Hub-Login: 1\n");
    assert_eq!(
        call(
            &f,
            &s,
            &login_header,
            "POST",
            "/auth/login",
            Some(&json!({"access_key":WRONG_KEY,"program":true}))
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
    assert_eq!(key_login(&f, &s, &key, None, true).status, 429);
    assert_eq!(f.count("SELECT count(*) FROM owner_sessions"), 0);
    let rotated = owner_key(&f, "rotate");
    assert_ne!(key, rotated);
    assert_eq!(key_login(&f, &s, &key, None, true).status, 401);
    let login = key_login(&f, &s, &rotated, None, true);
    let a = program_header(&f, &login);
    assert_eq!(call(&f, &s, &a, "GET", "/devices/me", None).status, 200);
    assert!(f.admin(&["owner", "revoke-all"]).status.success());
    assert_eq!(call(&f, &s, &a, "GET", "/devices/me", None).status, 401);
    let resumed = key_login(&f, &s, &rotated, Some(login.body["client"].clone()), true);
    let b = program_header(&f, &resumed);
    assert_eq!(
        call(&f, &s, &b, "GET", "/devices/me", None).body["device_id"],
        login.body["client"]["id"]
    );
    s.stop();
}

#[test]
fn schema_thirteen_local_conversion_preserves_conflicts_progress_and_exact_receipts() {
    let mut f = Fixture::new();
    let key = owner_key(&f, "init");
    let mut old = Server::start(&f);
    let session = key_login(&f, &old, &key, None, true);
    let client = session.body["client"].clone();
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

    let artifact = f.directory.path().join("schema-13");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    let original = artifact_bytes(&artifact);
    backup_ok(&f, "check", &artifact, None);
    let damaged = f.directory.path().join("bad-old-owner");
    fs::create_dir(&damaged).unwrap();
    copy_artifact_files(&artifact, &damaged);
    let c = Connection::open(damaged.join("database.sqlite3")).unwrap();
    c.execute("UPDATE owner_account SET username=' invalid '", [])
        .unwrap();
    c.close().unwrap();
    rehash_artifact(&damaged);
    assert!(
        !backup_command(&f, "check", &damaged, None)
            .output()
            .unwrap()
            .status
            .success()
    );

    let converted = owner_key(&f, "convert");
    assert!(!owner_terminal(&f, "convert").status.success());
    assert_eq!(f.count("PRAGMA user_version"), 23);
    assert_eq!(f.count("SELECT epoch FROM owner_access"), 2);
    assert_eq!(
        f.count("SELECT count(*) FROM owner_sessions WHERE revoked=0"),
        0
    );
    assert_eq!(f.snapshot(), retained);
    assert_eq!(
        f.rows("SELECT json_array(id,request_json,local_json,remote_json) FROM sync_conflicts"),
        candidates
    );
    let mut s = Server::start(&f);
    assert_eq!(push(&f, &s, &header, &body).status, 401);
    let legacy = f.header("legacy-login.headers", "X-Personal-Hub-Login: 1\n");
    assert_eq!(
        call(&f, &s, &legacy, "POST", "/auth/login",
            Some(&json!({"username":"old-owner","password":"test-only-legacy-password","program":true})),
        ).status,
        400
    );
    let resumed = key_login(&f, &s, &converted, Some(client.clone()), true);
    assert_eq!(resumed.body["client"], client);
    let resumed = program_header(&f, &resumed);
    assert_eq!(
        call(&f, &s, &resumed, "GET", "/devices/me", None).body["acknowledged_cursor"],
        1
    );
    assert_eq!(push(&f, &s, &resumed, &body).body, receipt.body);
    assert_eq!(push(&f, &s, &resumed, &competing).body, conflict.body);
    assert_eq!(f.snapshot(), retained);
    let upgraded = f.directory.path().join("schema-14");
    backup_ok(&f, "create", &f.db, Some(&upgraded));
    backup_ok(&f, "check", &upgraded, None);
    s.stop();

    let restored = restore_fixture(&artifact, "restored-schema-13");
    assert_eq!(artifact_bytes(&artifact), original);
    assert_ne!(restored.generation(), f.generation());
    assert_eq!(
        restored.count("SELECT verifier IS NULL FROM owner_access"),
        1
    );
    assert_eq!(
        restored.count("SELECT count(*) FROM owner_sessions WHERE revoked=0"),
        0
    );
    assert_eq!(
        restored
            .rows("SELECT json_array(id,request_json,local_json,remote_json) FROM sync_conflicts"),
        candidates
    );
    assert!(!owner_terminal(&restored, "init").status.success());
    let restored_key = owner_key(&restored, "convert");
    let mut rs = Server::start(&restored);
    assert_eq!(
        key_login(&restored, &rs, &restored_key, Some(client), true).status,
        409
    );
    let login = key_login(&restored, &rs, &restored_key, None, true);
    let new = program_header(&restored, &login);
    assert_eq!(
        call(&restored, &rs, &new, "GET", "/devices/me", None).body["baseline_required"],
        true
    );
    rs.stop();
}
