//! Provider recovery, chronological ordering, recipient preservation, and program OAuth checks.
use super::*;
use crate::support::mail_provider::{GRAPH_ATTACHMENT, MailProvider};
use std::collections::HashSet;

fn native_connect(f: &Fixture, s: &Server, h: &Path, peer: &MailProvider) {
    graph_connect(f, s, h, peer, "native-graph", json!({}));
}

#[test]
fn mail_graph_native_reauthorization_and_delta_reset() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = MailProvider::start();
    let mut s = start(&f, &peer);
    let login = key_login(&f, &s, &key, None, true);
    let mut app = ModuleReplica::open(&f, &s, program_header(&f, &login), "mail");
    app.sync(&f, &s, 1);
    let h = &app.header;
    create_account(&f, &s, h, "native-graph", "graph", "graph");
    native_connect(&f, &s, h, &peer);
    peer.graph_expire_message();
    let result = operation(&f, &s, h, "graph-native-first", "native-graph");
    assert_eq!(result["state"], "complete", "{result}");
    assert!(peer.refresh_count() >= 2);
    let id = source_object(&f, "native-graph", "g1");
    let current = object(&f, &s, h, "messages", &id);
    assert_eq!(current["data"]["remote_id"], "g1");
    assert_eq!(current["data"]["is_read"], false);
    let local = json!({"read":false,"tags":["native"],"archived":true,"links":[]});
    annotate(&f, &s, h, &current, local.clone());
    peer.graph_delete("g2");
    peer.graph_expire_delta();
    let reset = operation(&f, &s, h, "graph-native-reset", "native-graph");
    assert_eq!(reset["state"], "complete", "{reset}");
    assert_eq!(
        object(
            &f,
            &s,
            h,
            "messages",
            &source_object(&f, "native-graph", "g2")
        )["data"]["remote_missing"],
        true
    );
    assert_eq!(
        bytes(
            &f,
            current["data"]["attachments"][0]["blob"].as_str().unwrap()
        ),
        GRAPH_ATTACHMENT
    );
    let cursor_before = f.rows("SELECT cursor_json FROM mail_cursors ORDER BY account_id,scope");
    peer.graph_revoke();
    let revoked = operation(&f, &s, h, "graph-native-revoked", "native-graph");
    assert_eq!(revoked["state"], "failed", "{revoked}");
    assert_eq!(
        f.rows("SELECT cursor_json FROM mail_cursors ORDER BY account_id,scope"),
        cursor_before
    );
    assert_eq!(
        object(&f, &s, h, "accounts", "native-graph")["data"]["status"],
        "expired"
    );
    native_connect(&f, &s, h, &peer);
    let recovered = operation(&f, &s, h, "graph-native-recovered", "native-graph");
    assert_eq!(recovered["state"], "complete", "{recovered}");
    let retained = object(&f, &s, h, "messages", &id);
    assert_eq!(retained["data"]["local"], local);
    assert_eq!(retained["data"]["is_read"], current["data"]["is_read"]);
    app.sync(&f, &s, 1);
    peer.assert_clean();
    s.stop();
}

/// Real API/MCP pagination uses the same complete, chronological query.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mail_chronological_pages_and_mcp_cursor_survive_new_mail() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = MailProvider::start();
    for n in 0..27 {
        let id = format!("ordered-{n:02}");
        peer.add_graph_message(&id, &format!("Chronological sample {n:02}"));
        let time = format!("2026-11-{:02}T00:00:00Z", n + 1);
        peer.set_graph_message_times(&id, if n == 26 { None } else { Some(&time) }, None, false);
    }
    let mut s = start(&f, &peer);
    let h = browser(&f, &s, &key);
    create_account(&f, &s, &h, "outlook", "graph", "graph");
    graph_connect(&f, &s, &h, &peer, "outlook", json!({}));
    assert_eq!(
        operation(&f, &s, &h, "sync-initial", "outlook",)["state"],
        "complete"
    );

    let adapter = f.add("mail-order-mcp");
    let config = mcp_config(&f, &s.address, &adapter, "mail-order", false);
    let mut m = Mcp::start(&f, &config, rmcp::model::ProtocolVersion::V_2025_11_25).await;
    let started = Instant::now();
    let first = call(&f, &s, &h, "GET", "/mail/messages?limit=25", None);
    assert_eq!(first.status, 200);
    assert_eq!(first.body["items"].as_array().unwrap().len(), 25);
    assert_eq!(first.body["items"][0]["data"]["remote_id"], "ordered-25");
    assert_eq!(first.body["has_more"], true);
    assert!(first.bytes.len() <= 1024 * 1024);
    let cursor = first.body["next_after"].as_str().unwrap();
    assert!(cursor.len() > 64 && cursor.len() <= 1024);
    assert_eq!(m.ok("mail_messages", json!({"limit":25})).await, first.body);
    let second = call(
        &f,
        &s,
        &h,
        "GET",
        &format!("/mail/messages?limit=25&after={cursor}"),
        None,
    );
    assert_eq!(second.status, 200);
    assert_eq!(second.body["items"].as_array().unwrap().len(), 5);
    assert_eq!(second.body["items"][4]["data"]["remote_id"], "ordered-26");
    assert_eq!(second.body["has_more"], false);
    assert_eq!(
        m.ok("mail_messages", json!({"limit":25,"after":cursor}))
            .await,
        second.body
    );
    let rows: Vec<_> = first.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .chain(second.body["items"].as_array().unwrap())
        .collect();
    let unique: HashSet<_> = rows.iter().map(|v| v["id"].as_str().unwrap()).collect();
    assert_eq!(unique.len(), 30);
    let latest = &first.body["items"][0];
    let tagged = call(
        &f,
        &s,
        &h,
        "PUT",
        &format!("/mail/messages/{}/local", latest["id"].as_str().unwrap()),
        Some(
            &json!({"request_id":"tag-latest","base_version":latest["version"],"local":{"read":false,"tags":["only-latest"],"archived":false,"links":[]}}),
        ),
    );
    assert_eq!(tagged.status, 200, "{}", tagged.body);
    let filtered = m.ok("mail_messages", json!({"tag":"only-latest"})).await;
    assert_eq!(filtered["items"].as_array().unwrap().len(), 1);
    assert_eq!(filtered["items"][0]["id"], latest["id"]);
    assert_eq!(
        m.ok("mail_messages", json!({"after":cursor})).await["items"]
            .as_array()
            .unwrap()
            .len(),
        5
    );

    let fresh = m.ok("mail_messages", json!({"limit":25})).await;
    let cursor = fresh["next_after"].as_str().unwrap();
    // An unrelated write advances the global sequence without changing the inbox view.
    let changed = call(
        &f,
        &s,
        &h,
        "POST",
        "/todos",
        Some(
            &json!({"request_id":"unrelated-todo","id":"unrelated-todo","base_version":0,"title":"Outside mail"}),
        ),
    );
    assert_eq!(changed.status, 200);
    assert_eq!(
        m.ok("mail_messages", json!({"after":cursor})).await["items"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
    peer.add_graph_message("arrived", "New mail while paging");
    peer.set_graph_message_times("arrived", Some("2026-11-30T00:00:00Z"), None, false);
    assert_eq!(
        operation(&f, &s, &h, "sync-new", "outlook")["state"],
        "complete"
    );
    let changed = call(
        &f,
        &s,
        &h,
        "GET",
        &format!("/mail/messages?after={cursor}"),
        None,
    );
    assert_eq!(changed.status, 200);
    assert_eq!(
        m.ok("mail_messages", json!({"after":cursor})).await["items"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
    let newest = m.ok("mail_messages", json!({"limit":1})).await;
    assert_eq!(newest["items"][0]["data"]["remote_id"], "arrived");
    eprintln!(
        "30-message HTTP/MCP pagination and mutation scenario: {:?}",
        started.elapsed()
    );
    peer.assert_clean();
    m.close().await;
    s.stop();
}

/// Native clients use their own authenticated program session, without cookies
/// or a client-supplied callback URL. Only the isolated provider is contacted.
#[test]
fn mail_client_can_authorize_before_pulling_changes() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = MailProvider::start();
    let mut s = start(&f, &peer);
    let writer = program_header(&f, &key_login(&f, &s, &key, None, true));
    create_account(&f, &s, &writer, "native-graph", "graph", "graph");
    let login = key_login(&f, &s, &key, None, true);
    let mut app = ModuleReplica::open(&f, &s, program_header(&f, &login), "mail");
    let state = graph_authorization(&f, &s, &app.header, &peer, "native-graph");
    callback(&f, &s, &state, "complete");
    assert_eq!(
        object(&f, &s, &app.header, "accounts", "native-graph")["data"]["status"],
        "ready"
    );
    app.sync(&f, &s, 1);
    assert_eq!(app.records().len(), 1);
    assert!(app.records().keys().all(|key| key.starts_with("mail:")));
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
fn mail_program_sessions_authorize_graph_with_bound_one_use_state() {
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
    let log = fs::read_to_string(&s.log).unwrap();
    assert!(log.contains("component=\"oauth\"") && log.contains("operation=\"callback\""));
    assert!(!log.contains(&state) && !log.contains("isolated-code"));
    assert_eq!(
        f.count("SELECT revision FROM mail_credentials WHERE account_id='native-graph'"),
        1
    );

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
        "revoked-session",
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
            "revoked-session" => {
                let changed = f
                    .connection()
                    .execute(
                        "UPDATE owner_sessions SET revoked=1 WHERE csrf=?1",
                        [login.body["csrf"].as_str().unwrap()],
                    )
                    .unwrap();
                assert_eq!(changed, 1);
            }
            "absolute-expiry" => {
                f.connection()
                    .execute(
                        "UPDATE owner_sessions SET created_at=unixepoch()-100,last_seen=unixepoch()-100,expires_at=unixepoch()-1 WHERE receipt_namespace=?1",
                        [login.body["namespace"].as_str().unwrap()],
                    )
                    .unwrap();
            }
            "idle-expiry" => {
                f.connection()
                    .execute(
                        "UPDATE owner_sessions SET created_at=unixepoch()-2764800,last_seen=unixepoch()-2678400 WHERE receipt_namespace=?1",
                        [login.body["namespace"].as_str().unwrap()],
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
                        "UPDATE database_state SET generation=lower(hex(randomblob(32)))",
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
            "session" | "revoked-session" | "absolute-expiry" | "idle-expiry" | "epoch"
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
                .execute(
                    "UPDATE database_state SET generation=?1",
                    [&orig_generation],
                )
                .unwrap();
        }
        if reason == "epoch" {
            f.connection()
                .execute("UPDATE owner_access SET epoch=?1", [orig_epoch])
                .unwrap();
        }
    }
    peer.assert_clean();
    s.stop();
}

#[test]
fn mail_graph_isolates_single_message_error_and_persists_completed_folder_cursors() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = MailProvider::start();
    let mut s = start(&f, &peer);
    let h = browser(&f, &s, &key);
    create_account(&f, &s, &h, "outlook", "graph", "graph");
    graph_connect(&f, &s, &h, &peer, "outlook", json!({}));

    peer.fail_next_refresh();
    let temporary = operation(&f, &s, &h, "graph-transient-refresh", "outlook");
    assert_eq!(temporary["error"], "mail_remote_failure");
    assert_eq!(
        object(&f, &s, &h, "accounts", "outlook")["data"]["status"],
        "ready"
    );
    peer.graph_fail_message("g1", 500);
    let partial = operation(&f, &s, &h, "graph-partial-fail", "outlook");
    assert_eq!(partial["state"], "failed", "{partial}");
    assert_eq!(partial["error"], "mail_remote_failure");
    let log = fs::read_to_string(&s.log).unwrap();
    assert!(log.contains("operation=\"refresh\"") && log.contains("operation=\"sync\""));
    for secret in [
        "isolated-refresh",
        "isolated-graph-access",
        "SimulatedFailure",
        "Graph g2",
        "outlook@example.test",
    ] {
        assert!(!log.contains(secret));
    }
    assert_eq!(
        object(&f, &s, &h, "accounts", "outlook")["data"]["status"],
        "ready"
    );

    let g1 = object(&f, &s, &h, "messages", &source_object(&f, "outlook", "g1"));
    assert_eq!(g1["data"]["content_complete"], false);
    assert_eq!(g1["data"]["content_error"], "mail_remote_failure");
    for ok_id in ["g2", "g3"] {
        let msg = object(&f, &s, &h, "messages", &source_object(&f, "outlook", ok_id));
        assert_eq!(msg["data"]["content_complete"], true, "{ok_id}");
    }
    let scopes = f.rows("SELECT scope FROM mail_cursors WHERE account_id='outlook' ORDER BY scope");
    assert_eq!(
        scopes,
        vec![
            "folder:child".to_owned(),
            "folder:drafts".to_owned(),
            "folder:sent".to_owned()
        ]
    );

    peer.graph_clear_message_failure("g1");
    let recovered = operation(&f, &s, &h, "graph-partial-recover", "outlook");
    assert_eq!(recovered["state"], "complete", "{recovered}");
    let g1_recovered = object(&f, &s, &h, "messages", &source_object(&f, "outlook", "g1"));
    assert_eq!(g1_recovered["data"]["content_complete"], true);
    assert_eq!(g1_recovered["data"]["content_error"], Value::Null);
    assert_eq!(
        f.rows("SELECT scope FROM mail_cursors WHERE account_id='outlook' ORDER BY scope"),
        vec![
            "folder:child".to_owned(),
            "folder:drafts".to_owned(),
            "folder:inbox".to_owned(),
            "folder:sent".to_owned()
        ]
    );
    assert_eq!(
        f.count("SELECT count(*) FROM mail_objects WHERE kind='message'"),
        3
    );

    peer.add_graph_message("cloud-file", "cloud");
    peer.add_graph_message("gone", "deleted before fetch");
    peer.graph_fail_message("gone", 404);
    peer.graph_fail_message("g1", 404);
    peer.add_graph_message("poison", "oversized");
    peer.graph_fail_message("poison", 413);
    peer.add_graph_message("after-poison", "next");
    peer.add_graph_message("huge-file", "metadata");
    let result = operation(&f, &s, &h, "graph-skip-poison", "outlook");
    assert_eq!(result["state"], "complete", "{result}");
    let get = |id: &str| object(&f, &s, &h, "messages", &source_object(&f, "outlook", id));
    assert_eq!(
        get("poison")["data"]["content_error"],
        "mail_remote_content_too_large"
    );
    assert_eq!(get("after-poison")["data"]["content_complete"], true);
    assert_eq!(
        get("huge-file")["data"]["attachments"][0]["availability"],
        "too_large"
    );
    assert_eq!(
        get("cloud-file")["data"]["attachments"][0]["reference_url"],
        "https://example.test/share/file"
    );
    assert_eq!(f.count("SELECT count(*) FROM mail_objects WHERE kind='message' AND json_extract(data,'$.remote_id')='gone'"), 0);
    let missing = get("g1");
    assert_eq!(missing["data"]["remote_missing"], true);
    assert_eq!(missing["data"]["content_complete"], true);
    assert_eq!(missing["data"]["subject"], g1_recovered["data"]["subject"]);
    let version = get("poison")["version"].clone();
    assert_eq!(
        operation(&f, &s, &h, "graph-after-poison", "outlook")["state"],
        "complete"
    );
    assert_eq!(get("poison")["version"], version);
    peer.assert_clean();
    s.stop();
}
