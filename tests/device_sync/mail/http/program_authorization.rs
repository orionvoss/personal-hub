//! Native clients use their own authenticated program session, without cookies
//! or a client-supplied callback URL. Only the isolated provider is contacted.
use super::*;

#[test]
fn module_sync_mail_client_requires_local_baseline_before_provider_authorization() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = MailProvider::start();
    let mut s = start(&f, &peer);
    let writer = program_header(&f, &key_login(&f, &s, &key, None, true));
    create_account(&f, &s, &writer, "native-graph", "graph", "graph");
    create_account(&f, &s, &writer, "native-cloud", "cloud_mail", peer.origin());
    let login = module_login(&f, &s, &key, "mail", None);
    let h = module_header(&f, &login);
    for (path, body) in [
        ("/mail/accounts/native-graph/oauth/start", json!({})),
        (
            "/mail/accounts/native-cloud/cloud/authorize",
            json!({"email":"owner@example.test","password":CLOUD_PASSWORD}),
        ),
    ] {
        let response = call(&f, &s, &h, "POST", path, Some(&body));
        assert_eq!(response.status, 409, "{}", response.body);
        assert_eq!(response.body["error"], "baseline_required");
    }
    assert_eq!(f.count("SELECT count(*) FROM mail_authorizations"), 0);
    let mut app = ModuleReplica::open(&f, &s, h, "mail");
    app.sync(&f, &s, 1);
    let state = graph_authorization(&f, &s, &app.header, &peer, "native-graph");
    callback(&f, &s, &state, "complete");
    assert_eq!(
        object(&f, &s, &app.header, "accounts", "native-graph")["data"]["status"],
        "ready"
    );
    cloud_connect(&f, &s, &app.header, "native-cloud", "11");
    app.sync(&f, &s, 1);
    assert_eq!(app.records().len(), 2);
    assert!(app.records().keys().all(|key| key.starts_with("mail:")));
    assert_eq!(peer.send_count(), 0);
    peer.assert_clean();
    s.stop();
}

pub(super) fn graph_authorization(
    f: &Fixture,
    s: &Server,
    h: &Path,
    peer: &MailProvider,
    account: &str,
) -> String {
    let response = call(
        f,
        s,
        h,
        "POST",
        &format!("/mail/accounts/{account}/oauth/start"),
        Some(&json!({})),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    let url = reqwest::Url::parse(response.body["authorization_url"].as_str().unwrap()).unwrap();
    assert_eq!(url.origin().ascii_serialization(), peer.origin());
    let query: HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(query["code_challenge_method"], "S256");
    assert_eq!(
        reqwest::Url::parse(&query["redirect_uri"]).unwrap().path(),
        "/mail/oauth/callback"
    );
    assert!(!query.contains_key("session_token"));
    assert!(!query.contains_key("access_token"));
    assert_eq!(
        request(
            f,
            peer.origin().trim_start_matches("http://"),
            None,
            "GET",
            &format!("{}?{}", url.path(), url.query().unwrap()),
            None
        )
        .status,
        302
    );
    query["state"].clone()
}

pub(super) fn callback(f: &Fixture, s: &Server, state: &str, expected: &str) {
    let response = request(
        f,
        &s.address,
        None,
        "GET",
        &format!("/mail/oauth/callback?state={state}&code=isolated-code"),
        None,
    );
    assert_eq!(response.status, 303);
    assert!(
        response
            .headers
            .contains(&format!("location: /mail?authorization={expected}"))
    );
    assert!(response.bytes.is_empty());
    assert!(!response.headers.contains(state));
    assert!(!response.headers.contains("isolated-code"));
}

#[test]
fn mail_program_sessions_authorize_graph_and_cloud_with_bound_one_use_state() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = MailProvider::start();
    let mut s = start(&f, &peer);
    let login = key_login(&f, &s, &key, None, true);
    let h = program_header(&f, &login);
    assert_eq!(
        f.count("SELECT expires_at-created_at FROM owner_sessions"),
        90 * 24 * 60 * 60
    );
    create_account(&f, &s, &h, "native-graph", "graph", "graph");
    let state = graph_authorization(&f, &s, &h, &peer, "native-graph");
    // This is within the program's 30-day idle lifetime, beyond browser's 7.
    f.connection()
        .execute(
            "UPDATE owner_sessions SET created_at=unixepoch()-777600,last_seen=unixepoch()-691200",
            [],
        )
        .unwrap();
    callback(&f, &s, &state, "complete");
    let account = object(&f, &s, &h, "accounts", "native-graph");
    assert_eq!(account["data"]["status"], "ready");
    assert_eq!(account["data"]["address"], "outlook@example.test");
    assert_eq!(
        f.count("SELECT revision FROM mail_credentials WHERE account_id='native-graph'"),
        1
    );
    callback(&f, &s, &state, "failed");
    assert_eq!(
        f.count("SELECT revision FROM mail_credentials WHERE account_id='native-graph'"),
        1
    );

    create_account(&f, &s, &h, "native-cloud", "cloud_mail", peer.origin());
    let authorization = call(
        &f,
        &s,
        &h,
        "POST",
        "/mail/accounts/native-cloud/cloud/authorize",
        Some(&json!({"email":"owner@example.test","password":CLOUD_PASSWORD})),
    );
    assert_eq!(authorization.status, 200);
    assert_eq!(authorization.body["accounts"].as_array().unwrap().len(), 2);
    assert!(authorization.body.get("token").is_none());
    assert!(authorization.body.get("password").is_none());
    let selection = json!({"ticket":authorization.body["ticket"],"remote_account_id":"11"});
    let second_login = key_login(&f, &s, &key, None, true);
    let other = program_header(&f, &second_login);
    let mismatch = call(
        &f,
        &s,
        &other,
        "POST",
        "/mail/accounts/native-cloud/cloud/select",
        Some(&selection),
    );
    assert_eq!(mismatch.status, 400);
    assert_eq!(mismatch.body["error"], "mail_invalid_authorization_state");
    assert_eq!(
        f.count("SELECT consumed FROM mail_authorizations WHERE provider='cloud_mail'"),
        0
    );
    let selected = call(
        &f,
        &s,
        &h,
        "POST",
        "/mail/accounts/native-cloud/cloud/select",
        Some(&selection),
    );
    assert_eq!(selected.status, 200, "{}", selected.body);
    assert_eq!(selected.body["mail"]["data"]["status"], "ready");
    assert_eq!(selected.body["mail"]["data"]["remote_id"], "11");
    assert_eq!(
        call(
            &f,
            &s,
            &h,
            "POST",
            "/mail/accounts/native-cloud/cloud/select",
            Some(&selection)
        )
        .status,
        400
    );
    assert_eq!(
        f.count("SELECT revision FROM mail_credentials WHERE account_id='native-cloud'"),
        1
    );
    assert_eq!(peer.send_count(), 0);
    peer.assert_clean();
    s.stop();
}

#[test]
fn mail_program_oauth_rechecks_revocation_expiry_generation_and_account_version() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = MailProvider::start();
    let mut s = start(&f, &peer);
    let orig_generation = f.generation();
    let orig_epoch = f.count("SELECT epoch FROM owner_access");
    for (i, reason) in [
        "session",
        "device",
        "absolute-expiry",
        "idle-expiry",
        "state-expiry",
        "generation",
        "account-version",
        "epoch",
    ]
    .into_iter()
    .enumerate()
    {
        let login = key_login(&f, &s, &key, None, true);
        let h = program_header(&f, &login);
        let acct = format!("native-graph-{i}");
        create_account(&f, &s, &h, &acct, "graph", "graph");
        let state = graph_authorization(&f, &s, &h, &peer, &acct);
        match reason {
            "session" => {
                assert_eq!(
                    call(&f, &s, &h, "POST", "/auth/logout", Some(&json!({}))).status,
                    200
                );
            }
            "device" => {
                assert!(
                    f.admin(&[
                        "device",
                        "revoke",
                        login.body["client"]["id"].as_str().unwrap()
                    ])
                    .status
                    .success()
                );
            }
            "absolute-expiry" => {
                f.connection()
                    .execute(
                        "UPDATE owner_sessions SET created_at=unixepoch()-100,last_seen=unixepoch()-100,expires_at=unixepoch()-1 WHERE client_id=?1",
                        [login.body["client"]["id"].as_str().unwrap()],
                    )
                    .unwrap();
            }
            "idle-expiry" => {
                f.connection()
                    .execute(
                        "UPDATE owner_sessions SET created_at=unixepoch()-2764800,last_seen=unixepoch()-2678400 WHERE client_id=?1",
                        [login.body["client"]["id"].as_str().unwrap()],
                    )
                    .unwrap();
            }
            "state-expiry" => {
                f.connection()
                    .execute(
                        "UPDATE mail_authorizations SET expires_at=unixepoch()-1 WHERE account_id=?1",
                        [&acct],
                    )
                    .unwrap();
            }
            "generation" => {
                f.connection()
                    .execute(
                        "UPDATE sync_history SET generation=lower(hex(randomblob(32)))",
                        [],
                    )
                    .unwrap();
            }
            "account-version" => {
                assert_eq!(call(&f, &s, &h, "PUT", &format!("/mail/accounts/{acct}"), Some(&json!({"request_id":format!("changed-{acct}"),"base_version":1,"label":"Changed while authorizing","enabled":true}))).status, 200);
            }
            "epoch" => {
                f.connection()
                    .execute("UPDATE owner_access SET epoch=epoch+1", [])
                    .unwrap();
            }
            _ => unreachable!(),
        }
        callback(&f, &s, &state, "failed");
        assert_eq!(
            f.count("SELECT count(*) FROM mail_credentials"),
            0,
            "{reason}"
        );
        if matches!(
            reason,
            "session" | "device" | "absolute-expiry" | "idle-expiry" | "epoch"
        ) {
            assert_eq!(
                call(
                    &f,
                    &s,
                    &h,
                    "POST",
                    &format!("/mail/accounts/{acct}/oauth/start"),
                    Some(&json!({}))
                )
                .status,
                401,
                "{reason}"
            );
        }
        if reason == "generation" {
            assert_eq!(
                call(
                    &f,
                    &s,
                    &h,
                    "POST",
                    &format!("/mail/accounts/{acct}/oauth/start"),
                    Some(&json!({}))
                )
                .status,
                409
            );
            f.connection()
                .execute("UPDATE sync_history SET generation=?1", [&orig_generation])
                .unwrap();
        }
        if reason == "epoch" {
            f.connection()
                .execute("UPDATE owner_access SET epoch=?1", [orig_epoch])
                .unwrap();
        }
        assert_eq!(peer.send_count(), 0);
    }
    peer.assert_clean();
    s.stop();
}

#[test]
fn mail_program_cloud_selection_rejects_expired_revoked_or_stale_authorization() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = MailProvider::start();
    let mut s = start(&f, &peer);
    let orig_generation = f.generation();
    for (i, reason) in ["session", "state-expiry", "generation", "account-version"]
        .into_iter()
        .enumerate()
    {
        let h = program_header(&f, &key_login(&f, &s, &key, None, true));
        let acct = format!("native-cloud-{i}");
        create_account(&f, &s, &h, &acct, "cloud_mail", peer.origin());
        let authorization = call(
            &f,
            &s,
            &h,
            "POST",
            &format!("/mail/accounts/{acct}/cloud/authorize"),
            Some(&json!({"email":"owner@example.test","password":CLOUD_PASSWORD})),
        );
        assert_eq!(authorization.status, 200);
        let selection = json!({"ticket":authorization.body["ticket"],"remote_account_id":"11"});
        let expected = match reason {
            "session" => {
                assert_eq!(
                    call(&f, &s, &h, "POST", "/auth/logout", Some(&json!({}))).status,
                    200
                );
                401
            }
            "state-expiry" => {
                f.connection()
                    .execute(
                        "UPDATE mail_authorizations SET expires_at=unixepoch()-1 WHERE account_id=?1",
                        [&acct],
                    )
                    .unwrap();
                400
            }
            "generation" => {
                f.connection()
                    .execute(
                        "UPDATE sync_history SET generation=lower(hex(randomblob(32)))",
                        [],
                    )
                    .unwrap();
                409
            }
            "account-version" => {
                assert_eq!(call(&f, &s, &h, "PUT", &format!("/mail/accounts/{acct}"), Some(&json!({"request_id":format!("changed-{acct}"),"base_version":1,"label":"Changed while authorizing","enabled":true}))).status, 200);
                409
            }
            _ => unreachable!(),
        };
        assert_eq!(
            call(
                &f,
                &s,
                &h,
                "POST",
                &format!("/mail/accounts/{acct}/cloud/select"),
                Some(&selection)
            )
            .status,
            expected,
            "{reason}"
        );
        if reason == "generation" {
            f.connection()
                .execute("UPDATE sync_history SET generation=?1", [&orig_generation])
                .unwrap();
        }
        assert_eq!(
            f.count("SELECT count(*) FROM mail_credentials"),
            0,
            "{reason}"
        );
    }
    peer.assert_clean();
    s.stop();
}
