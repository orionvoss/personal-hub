//! Provider recovery, chronological ordering, recipient preservation, and program OAuth checks.
use super::*;
use crate::support::mail_provider::{CLOUD_PASSWORD, GRAPH_ATTACHMENT, MailProvider};
use std::collections::HashSet;

pub(super) fn bcc_only(account: &str) -> Value {
    let mut data = draft_data(account, "Explicit Bcc-only send");
    let recipient = data["to"].take();
    data["bcc"] = recipient;
    data["to"] = json!([]);
    data
}

pub(super) fn legacy_rejection_remains_cached(f: &Fixture, s: &Server, h: &Path) {
    // A synthetic schema-20 rejection, preserved byte-for-byte by schema 21.
    let canonical = r#"{"request_id":"legacy-recipient","mail_object_id":"legacy-recipient-op","base_version":0,"operation":{"type":"queue","account_id":"outlook","action":{"type":"send","draft_id":"graph-draft","draft_version":1,"retry_of":null,"duplicate_warning_ack":false}}}"#;
    let response = json!({"error":"mail_recipient_required","current":null});
    let c = f.connection();
    let device: String = c
        .query_row(
            "SELECT device_id FROM mail_requests WHERE request_id='create-graph-draft'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let reference: i64 = c
        .query_row("SELECT max(sequence) FROM sync_changes", [], |r| r.get(0))
        .unwrap();
    c.execute("INSERT INTO mail_requests(device_id,request_id,request_json,response_status,response_json,reference_sequence,rule_version) VALUES(?1,'legacy-recipient',?2,409,?3,?4,1)",
        (device, canonical, response.to_string(), reference)).unwrap();
    let request: Value = serde_json::from_str(canonical).unwrap();
    let retried = call(
        f,
        s,
        h,
        "POST",
        "/mail/operations",
        Some(&json!({
            "request_id":request["request_id"],"id":request["mail_object_id"],"base_version":0,
            "account_id":"outlook","action":request["operation"]["action"],"confirm":true
        })),
    );
    assert_eq!(retried.status, 409, "{}", retried.body);
    assert_eq!(retried.body, response);
    assert_eq!(
        c.query_row(
            "SELECT request_json FROM mail_requests WHERE request_id='legacy-recipient'",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        canonical
    );
    assert_eq!(
        f.count("SELECT rule_version FROM mail_requests WHERE request_id='legacy-recipient'"),
        1
    );
    assert_eq!(
        f.count("SELECT rule_version FROM mail_requests WHERE request_id='create-graph-draft'"),
        3
    );
}

pub(super) fn assert_graph_recipients(f: &Fixture, remote: &str) {
    let id = source_object(f, "outlook", remote);
    let hash: String = f
        .connection()
        .query_row(
            "SELECT json_extract(data,'$.raw.hash') FROM mail_objects WHERE id=?1",
            [&id],
            |r| r.get(0),
        )
        .unwrap();
    let raw: Value = serde_json::from_slice(&bytes(f, &hash)).unwrap();
    assert_eq!(raw["message"]["toRecipients"], json!([]));
    assert_eq!(
        raw["message"]["bccRecipients"][0]["emailAddress"]["address"],
        "recipient@example.test"
    );
}

pub(super) fn cloud_still_rejects_bcc(f: &Fixture, s: &Server, h: &Path) {
    let response = call(
        f,
        s,
        h,
        "POST",
        "/mail/drafts",
        Some(&json!({
            "request_id":"cloud-bcc","id":"unsupported-bcc","base_version":0,"data":bcc_only("cloud-one")
        })),
    );
    assert_eq!(response.status, 409);
    assert_eq!(response.body["error"], "mail_capability_unavailable");
    assert_eq!(
        f.count("SELECT rule_version FROM mail_requests WHERE request_id='cloud-bcc'"),
        3
    );
}

fn native_connect(f: &Fixture, s: &Server, h: &Path, peer: &MailProvider) {
    graph_connect(
        f,
        s,
        h,
        peer,
        "native-graph",
        json!({"return_to":"android_mail"}),
    );
}

#[test]
fn mail_graph_native_reauthorization_delta_reset_and_real_source_operations() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = MailProvider::start();
    let mut s = start(&f, &peer);
    let login = module_login(&f, &s, &key, "mail", None);
    let mut app = ModuleReplica::open(&f, &s, module_header(&f, &login), "mail");
    app.sync(&f, &s, 1);
    let h = &app.header;
    create_account(&f, &s, h, "native-graph", "graph", "graph");
    native_connect(&f, &s, h, &peer);
    peer.graph_expire_message();
    let result = operation(
        &f,
        &s,
        h,
        "graph-native-first",
        "native-graph",
        json!({"type":"sync"}),
    );
    assert_eq!(result["data"]["state"], "confirmed", "{result}");
    assert!(peer.refresh_count() >= 2);
    let id = source_object(&f, "native-graph", "g1");
    let current = object(&f, &s, h, "messages", &id);
    let read = operation(
        &f,
        &s,
        h,
        "graph-native-read",
        "native-graph",
        json!({"type":"set_read","message_id":id,"source_version":current["version"],"is_read":true}),
    );
    assert_eq!(read["data"]["state"], "confirmed", "{read}");
    let current = object(&f, &s, h, "messages", &id);
    assert_eq!(current["data"]["is_read"], true);
    let folder:String=f.connection().query_row("SELECT object_id FROM mail_remote_ids WHERE account_id='native-graph' AND kind='folder' AND remote_id='child'",[],|r|r.get(0)).unwrap();
    let moved = operation(
        &f,
        &s,
        h,
        "graph-native-move",
        "native-graph",
        json!({"type":"move","message_id":id,"source_version":current["version"],"folder_id":folder}),
    );
    assert_eq!(moved["data"]["state"], "confirmed", "{moved}");
    let current = object(&f, &s, h, "messages", &id);
    assert_eq!(current["data"]["remote_id"], "g1");
    assert_eq!(current["data"]["folder_ids"], json!([folder]));
    let deleted = operation(
        &f,
        &s,
        h,
        "graph-native-trash",
        "native-graph",
        json!({"type":"delete","message_id":id,"source_version":current["version"]}),
    );
    assert_eq!(deleted["data"]["state"], "confirmed", "{deleted}");
    let current = object(&f, &s, h, "messages", &id);
    assert_eq!(current["data"]["remote_missing"], false);
    peer.graph_delete("g2");
    peer.graph_expire_delta();
    let reset = operation(
        &f,
        &s,
        h,
        "graph-native-reset",
        "native-graph",
        json!({"type":"sync"}),
    );
    assert_eq!(reset["data"]["state"], "confirmed", "{reset}");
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
    let revoked = operation(
        &f,
        &s,
        h,
        "graph-native-revoked",
        "native-graph",
        json!({"type":"sync"}),
    );
    assert_eq!(revoked["data"]["state"], "failed", "{revoked}");
    assert_eq!(
        f.rows("SELECT cursor_json FROM mail_cursors ORDER BY account_id,scope"),
        cursor_before
    );
    assert_eq!(
        object(&f, &s, h, "accounts", "native-graph")["data"]["status"],
        "expired"
    );
    native_connect(&f, &s, h, &peer);
    let recovered = operation(
        &f,
        &s,
        h,
        "graph-native-recovered",
        "native-graph",
        json!({"type":"sync"}),
    );
    assert_eq!(recovered["data"]["state"], "confirmed", "{recovered}");
    for mode in ["reply", "reply_all", "forward"] {
        let draft_id = format!("graph-{mode}-draft");
        let mut data = draft_data("native-graph", &format!("Graph {mode}"));
        data["mode"] = json!(mode);
        data["source_message_id"] = json!(source_object(&f, "native-graph", "g3"));
        data["cc"] = json!([{"name":"Copy","address":"copy@example.test"}]);
        data["bcc"] = json!([{"name":"Private","address":"private@example.test"}]);
        draft(&f, &s, h, &draft_id, data);
        let sent = operation(
            &f,
            &s,
            h,
            &format!("graph-{mode}-send"),
            "native-graph",
            json!({"type":"send","draft_id":draft_id,"draft_version":1,"retry_of":null,"duplicate_warning_ack":false}),
        );
        assert_eq!(sent["data"]["state"], "accepted", "{sent}");
    }
    assert_eq!(peer.send_count(), 3);
    let synced = operation(
        &f,
        &s,
        h,
        "graph-native-final",
        "native-graph",
        json!({"type":"sync"}),
    );
    assert_eq!(synced["data"]["state"], "confirmed", "{synced}");
    let remote = object(&f, &s, h, "operations", "graph-reply-send")["data"]["remote_ids"][0]
        .as_str()
        .unwrap()
        .to_owned();
    let sent = object(
        &f,
        &s,
        h,
        "messages",
        &source_object(&f, "native-graph", &remote),
    );
    assert_eq!(sent["data"]["bcc"][0]["address"], "private@example.test");
    app.sync(&f, &s, 1);
    assert_eq!(peer.send_count(), 3);
    peer.assert_clean();
    s.stop();
}

/// Real API/MCP pagination uses the same complete, chronological query.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mail_chronological_pages_and_mcp_cursor_reject_new_mail() {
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
        operation(
            &f,
            &s,
            &h,
            "sync-initial",
            "outlook",
            json!({"type":"sync"})
        )["data"]["state"],
        "confirmed"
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
            &json!({"request_id":"tag-latest","base_version":latest["version"],"local":{"tags":["only-latest"],"archived":false,"links":[]}}),
        ),
    );
    assert_eq!(tagged.status, 200, "{}", tagged.body);
    let filtered = m.ok("mail_messages", json!({"tag":"only-latest"})).await;
    assert_eq!(filtered["items"].as_array().unwrap().len(), 1);
    assert_eq!(filtered["items"][0]["id"], latest["id"]);
    assert_eq!(
        m.call("mail_messages", json!({"after":cursor})).await["error"],
        "mail_list_changed"
    );

    let fresh = m.ok("mail_messages", json!({"limit":25})).await;
    let cursor = fresh["next_after"].as_str().unwrap();
    // A Hub draft changes global sequence but cannot alter the inbox view.
    draft(
        &f,
        &s,
        &h,
        "unrelated-draft",
        draft_data("outlook", "No implicit send"),
    );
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
        operation(&f, &s, &h, "sync-new", "outlook", json!({"type":"sync"}))["data"]["state"],
        "confirmed"
    );
    let changed = call(
        &f,
        &s,
        &h,
        "GET",
        &format!("/mail/messages?after={cursor}"),
        None,
    );
    assert_eq!(changed.status, 409);
    assert_eq!(changed.body["error"], "mail_list_changed");
    assert_eq!(
        m.call("mail_messages", json!({"after":cursor})).await["error"],
        "mail_list_changed"
    );
    let newest = m.ok("mail_messages", json!({"limit":1})).await;
    assert_eq!(newest["items"][0]["data"]["remote_id"], "arrived");
    assert_eq!(peer.send_count(), 0);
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
