use super::*;
use crate::support::mail_provider::{GRAPH_ATTACHMENT, GRAPH_MIME, MailProvider};

mod gmail;
mod inbound;
mod providers;
mod trash;

fn batch(f: &Fixture, s: &Server, h: &Path, key: &str, action: Value) -> Response {
    call(
        f,
        s,
        h,
        "POST",
        "/mail/trash",
        Some(&json!({"request_id":key,"batch":action})),
    )
}

pub(super) fn graph_connect(
    f: &Fixture,
    s: &Server,
    h: &Path,
    peer: &MailProvider,
    account: &str,
    body: Value,
) -> String {
    let auth = call(
        f,
        s,
        h,
        "POST",
        &format!("/mail/accounts/{account}/oauth/start"),
        Some(&body),
    );
    assert_eq!(auth.status, 200, "{}", auth.body);
    let authorize = reqwest::Url::parse(auth.body["authorization_url"].as_str().unwrap()).unwrap();
    assert_eq!(authorize.origin().ascii_serialization(), peer.origin());
    let query: HashMap<_, _> = authorize.query_pairs().into_owned().collect();
    assert_eq!(query["scope"], "offline_access User.Read Mail.Read");
    assert_eq!(query["code_challenge_method"], "S256");
    assert_eq!(query["code_challenge"].len(), 43);
    // The isolated authorization endpoint checks the verifier against this challenge
    // when the production callback exchanges the code at its token endpoint.
    assert_eq!(
        request(
            f,
            peer.origin().trim_start_matches("http://"),
            None,
            "GET",
            &format!("{}?{}", authorize.path(), authorize.query().unwrap()),
            None,
        )
        .status,
        302
    );
    let state = query["state"].clone();
    let connected = request(
        f,
        &s.address,
        None,
        "GET",
        &format!("/mail/oauth/callback?state={state}&code=isolated-code"),
        None,
    );
    assert_eq!(connected.status, 303);
    state
}

fn start(f: &Fixture, peer: &MailProvider) -> Server {
    let mut command = f.command();
    peer.configure(&mut command);
    Server::start_command(f, command)
}

fn browser(f: &Fixture, s: &Server, key: &str) -> PathBuf {
    let login = key_login(f, s, key, None, false);
    cookie_header(f, &login, true, None)
}

fn create_account(f: &Fixture, s: &Server, h: &Path, id: &str, provider: &str, config: &str) {
    let result = call(
        f,
        s,
        h,
        "POST",
        "/mail/accounts",
        Some(
            &json!({"request_id":format!("create-{id}"),"id":id,"base_version":0,"provider":provider,"config_id":config,"label":id}),
        ),
    );
    assert_eq!(result.status, 200, "{}", result.body);
}

fn object(f: &Fixture, s: &Server, h: &Path, kind: &str, id: &str) -> Value {
    let r = call(f, s, h, "GET", &format!("/mail/{kind}/{id}"), None);
    assert_eq!(r.status, 200, "{}", r.body);
    r.body["mail"].clone()
}

pub(super) fn trigger(f: &Fixture, s: &Server, h: &Path, request: &str, account: &str) -> Value {
    let response = call(
        f,
        s,
        h,
        "POST",
        &format!("/mail/accounts/{account}/sync"),
        Some(&json!({"request_id":request,"confirm":true})),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    assert_eq!(response.body["sync"]["request_id"], request);
    response.body
}

pub(super) fn sync_status(f: &Fixture, s: &Server, h: &Path, account: &str) -> Value {
    let result = call(
        f,
        s,
        h,
        "GET",
        &format!("/mail/accounts/{account}/sync"),
        None,
    );
    assert_eq!(result.status, 200, "{}", result.body);
    result.body["sync"].clone()
}

fn wait_sync(f: &Fixture, s: &Server, h: &Path, request: &str, account: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let result = sync_status(f, s, h, account);
        assert_eq!(result["request_id"], request);
        if result["state"] != "running" {
            return result;
        }
        assert!(Instant::now() < deadline, "mail sync timed out: {request}");
        thread::sleep(Duration::from_millis(30));
    }
}

pub(super) fn operation(f: &Fixture, s: &Server, h: &Path, id: &str, account: &str) -> Value {
    trigger(f, s, h, id, account);
    wait_sync(f, s, h, id, account)
}

fn annotate(f: &Fixture, s: &Server, h: &Path, message: &Value, local: Value) -> Value {
    let id = message["id"].as_str().unwrap();
    let result = call(
        f,
        s,
        h,
        "PUT",
        &format!("/mail/messages/{id}/local"),
        Some(
            &json!({"request_id":format!("organize-{}-{}", &id[..24], message["version"]),"base_version":message["version"],"local":local}),
        ),
    );
    assert_eq!(result.status, 200, "{}", result.body);
    assert_eq!(result.body["mail"]["data"]["local"], local);
    result.body["mail"].clone()
}

pub(super) fn source_object(f: &Fixture, account: &str, remote: &str) -> String {
    f.connection().query_row("SELECT object_id FROM mail_remote_ids WHERE account_id=?1 AND kind='message' AND remote_id=?2",(account,remote),|r|r.get(0)).unwrap()
}

fn bytes(f: &Fixture, hash: &str) -> Vec<u8> {
    f.connection()
        .query_row("SELECT bytes FROM mail_blobs WHERE hash=?1", [hash], |r| {
            r.get(0)
        })
        .unwrap()
}

fn mail_rows(f: &Fixture) -> Vec<Vec<String>> {
    ["SELECT json_array(id,kind,version,deleted,data) FROM mail_objects ORDER BY id",
     "SELECT json_array(sequence,receipt_namespace,mail_id,version,deleted,mail_data) FROM object_changes WHERE entity_type='mail' ORDER BY sequence",
     "SELECT json_array(receipt_namespace,request_id,request_json,response_status,response_json,reference_sequence) FROM mail_requests ORDER BY receipt_namespace,request_id",
     "SELECT json_array(id,observation_json,response_json,reference_sequence) FROM mail_effect_receipts ORDER BY id",
     "SELECT json_array(actor_id,request_id,account_id,generation,started_at,finished_at,state,error) FROM mail_sync_runs ORDER BY actor_id,request_id",
     "SELECT json_array(hash,byte_length,hex(bytes)) FROM mail_blobs ORDER BY hash"].map(|sql|f.rows(sql)).to_vec()
}

#[test]
fn mail_preview_requires_a_current_browser_ticket_and_leaves_read_state_alone() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = MailProvider::start();
    peer.add_graph_message("preview-planning", "HTML preview fixture");
    let mut s = start(&f, &peer);
    let h = browser(&f, &s, &key);
    create_account(&f, &s, &h, "outlook", "graph", "graph");
    graph_connect(&f, &s, &h, &peer, "outlook", json!({}));
    assert_eq!(
        operation(&f, &s, &h, "preview-sync", "outlook")["state"],
        "complete"
    );
    let id = source_object(&f, "outlook", "preview-planning");
    let snapshot = object(&f, &s, &h, "messages", &id);
    let route = format!("/mail/messages/{id}/preview-ticket");
    let body = json!({"version":snapshot["version"],"external_images":false});
    let headers = std::fs::read_to_string(&h).unwrap();
    let cookie = headers.lines().next().unwrap();
    let navigation = f.header(
        "preview-frame.headers",
        &format!("{cookie}\nSec-Fetch-Site: same-origin\nSec-Fetch-Dest: iframe\nSec-Fetch-Mode: navigate\n"),
    );
    let without_csrf = f.header(
        "preview-without-csrf.headers",
        &headers.lines().take(1).collect::<Vec<_>>().join("\n"),
    );
    assert_eq!(
        call(&f, &s, &without_csrf, "POST", &route, Some(&body)).status,
        401
    );
    let fake = format!("/mail/preview?ticket={}", "c".repeat(64));
    assert_eq!(call(&f, &s, &navigation, "GET", &fake, None).status, 401);

    let issue = || {
        let reply = call(&f, &s, &h, "POST", &route, Some(&body));
        assert_eq!(reply.status, 200);
        format!(
            "/mail/preview?ticket={}",
            reply.body["ticket"].as_str().unwrap()
        )
    };
    let ticket = issue();
    let page = call(&f, &s, &navigation, "GET", &ticket, None);
    assert_eq!(page.status, 200);
    assert!(page.headers.contains("img-src data:\r\n"));
    let html = std::str::from_utf8(&page.bytes).unwrap();
    assert!(html.contains("data:image/png;base64,"));
    assert!(html.contains("color:navy") && !html.contains("position:"));
    assert!(!html.contains("untrusted()") && !html.contains("<form"));
    assert!(!html.contains("remote.png") && !html.contains("insecure.png"));
    assert!(html.contains("target=\"_blank\"") && html.contains("rel=\"noopener noreferrer\""));
    assert_eq!(call(&f, &s, &navigation, "GET", &ticket, None).status, 401);
    assert_eq!(object(&f, &s, &h, "messages", &id), snapshot);

    let revoked = issue();
    assert_eq!(
        call(&f, &s, &h, "POST", "/auth/logout", Some(&json!({}))).status,
        200
    );
    assert_eq!(call(&f, &s, &navigation, "GET", &revoked, None).status, 401);
    peer.assert_clean();
    s.stop();
}

#[test]
fn mail_graph_formal_oauth_delta_content_and_backup_after_restart() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = MailProvider::start();
    let mut s = start(&f, &peer);
    let h = browser(&f, &s, &key);
    create_account(&f, &s, &h, "outlook", "graph", "graph");
    let state = graph_connect(&f, &s, &h, &peer, "outlook", json!({}));
    let callback = format!("/mail/oauth/callback?state={state}&code=isolated-code");
    assert_eq!(
        object(&f, &s, &h, "accounts", "outlook")["data"]["status"],
        "ready"
    );
    let replayed = request(&f, &s.address, None, "GET", &callback, None);
    assert_eq!(replayed.status, 303);
    assert!(
        replayed
            .headers
            .contains("location: /mail?authorization=failed")
    );
    let synced = operation(&f, &s, &h, "graph-sync", "outlook");
    assert_eq!(synced["state"], "complete", "{synced}");
    assert_eq!(peer.refresh_count(), 1);
    assert_eq!(
        f.count("SELECT count(*) FROM mail_objects WHERE kind='folder'"),
        4
    );
    assert_eq!(
        f.count("SELECT count(*) FROM mail_objects WHERE kind='message'"),
        3
    );
    let g1 = source_object(&f, "outlook", "g1");
    let message = object(&f, &s, &h, "messages", &g1);
    assert_eq!(message["data"]["content_complete"], true);
    assert_eq!(
        message["data"]["reply_to"][0]["address"],
        "reply@example.test"
    );
    assert_eq!(
        bytes(&f, message["data"]["mime"]["hash"].as_str().unwrap()),
        GRAPH_MIME
    );
    let attachment_hash = message["data"]["attachments"][0]["blob"].as_str().unwrap();
    assert_eq!(bytes(&f, attachment_hash), GRAPH_ATTACHMENT);
    let downloaded = call(
        &f,
        &s,
        &h,
        "GET",
        &format!("/mail/blobs/{attachment_hash}"),
        None,
    );
    assert_eq!(downloaded.bytes, GRAPH_ATTACHMENT);
    let content = call(
        &f,
        &s,
        &h,
        "GET",
        &format!("/mail/messages/{g1}/content"),
        None,
    );
    assert!(
        content.body["content"]["html"]
            .as_str()
            .unwrap()
            .contains("Graph complete body")
    );
    peer.add_graph_message("g4", "External new message");
    let synced = operation(&f, &s, &h, "graph-incremental", "outlook");
    assert_eq!(synced["state"], "complete");
    assert_eq!(
        f.count("SELECT count(*) FROM mail_objects WHERE kind='message'"),
        4
    );

    s.stop();
    let mut restarted = start(&f, &peer);
    assert_eq!(sync_status(&f, &restarted, &h, "outlook"), synced);
    let encrypted = f
        .rows("SELECT encrypted_json FROM mail_credentials")
        .join("");
    assert!(
        !encrypted.contains("isolated-graph-access") && !encrypted.contains("isolated-refresh")
    );
    for secret in [
        "isolated-graph-access",
        "isolated-refresh",
        "isolated-client-secret",
    ] {
        assert!(!fs::read_to_string(&restarted.log).unwrap().contains(secret));
    }
    restarted.stop();
    let before = mail_rows(&f);
    let artifact = f.directory.path().join("graph-content-backup");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    let restored = restore_fixture(&artifact, "graph-restored");
    assert_eq!(mail_rows(&restored), before);
    assert_eq!(bytes(&restored, attachment_hash), GRAPH_ATTACHMENT);
    assert_corruptions_rejected(
        &f,
        &artifact,
        &[(
            "damaged-mail",
            &format!(
                "UPDATE mail_blobs SET bytes=zeroblob(byte_length) WHERE hash='{attachment_hash}';"
            ),
        )],
    );
    peer.assert_clean();
}

#[test]
fn mail_retired_routes_and_mutations_are_rejected_without_provider_calls() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = MailProvider::start();
    let mut s = start(&f, &peer);
    let h = browser(&f, &s, &key);
    create_account(&f, &s, &h, "outlook", "graph", "graph");
    for (method, path) in [
        ("GET", "/mail/drafts"),
        ("POST", "/mail/drafts"),
        ("GET", "/mail/drafts/old"),
        ("PUT", "/mail/drafts/old"),
        ("DELETE", "/mail/drafts/old"),
        ("POST", "/mail/blobs"),
        ("POST", "/mail/operations"),
        ("POST", "/mail/operations/frozen-send/execute"),
        ("POST", "/mail/accounts/old/cloud/authorize"),
        ("POST", "/mail/accounts/old/cloud/select"),
    ] {
        assert_eq!(
            call(&f, &s, &h, method, path, None).status,
            404,
            "{method} {path}"
        );
    }
    let old_account = call(
        &f,
        &s,
        &h,
        "POST",
        "/mail/accounts",
        Some(
            &json!({"request_id":"create-old","id":"old","base_version":0,"provider":"cloud_mail","config_id":peer.origin(),"label":"Retired"}),
        ),
    );
    assert_eq!(old_account.status, 400);
    let retired = call(
        &f,
        &s,
        &h,
        "POST",
        "/mail/commands",
        Some(
            &json!({"request_id":"old-command","mail_object_id":"draft","base_version":0,
            "operation":{"type":"create_draft","data":{}}}),
        ),
    );
    assert_eq!(retired.status, 400);
    let unconfirmed = call(
        &f,
        &s,
        &h,
        "POST",
        "/mail/accounts/outlook/sync",
        Some(&json!({"request_id":"not-confirmed","confirm":false})),
    );
    assert_eq!(unconfirmed.status, 400);
    assert_eq!(unconfirmed.body["error"], "mail_confirmation_required");
    assert_eq!(f.count("SELECT count(*) FROM mail_sync_runs"), 0);
    assert_eq!(f.count("SELECT count(*) FROM mail_requests"), 1);
    assert_eq!(f.count("SELECT count(*) FROM mail_blobs"), 0);
    assert_eq!(f.count("SELECT count(*) FROM mail_cursors"), 0);
    peer.assert_clean();
    s.stop();
}

/// Explicit browser fixture process: no production endpoints or hooks are added.
#[test]
#[ignore = "manual isolated browser peer; stop the owning test process when finished"]
fn mail_provider_browser_fixture() {
    let peer = MailProvider::start();
    println!("MAIL_PROVIDER_ORIGIN={}", peer.origin());
    println!("MAIL_PROVIDER_KEY_FILE={}", peer.key_file().display());
    println!(
        "Only synthetic credentials; use configure() values and override GRAPH_REDIRECT_URI with the isolated Hub callback URL."
    );
    loop {
        thread::sleep(Duration::from_secs(30));
    }
}

/// Opt-in browser fixture using the normal server and existing local mail peer.
#[test]
#[ignore = "owned by scripts/ui-browser-fixture.sh; isolated browser acceptance only"]
fn mail_workspace_browser_fixture() {
    let stop_file =
        PathBuf::from(std::env::var("PHUB_UI_STOP_FILE").expect("use ui-browser-fixture.sh"));
    let port: u16 = std::env::var("PHUB_UI_PORT")
        .unwrap_or_else(|_| "3391".into())
        .parse()
        .expect("PHUB_UI_PORT must be a port number");
    assert_ne!(port, 0, "browser fixture needs a fixed local port");
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = MailProvider::start();
    peer.add_graph_message("preview-planning", "项目评审：本周安排与待确认事项（模拟）");
    peer.add_graph_message("preview-notes", "资料已整理，会议记录供你查阅（模拟）");
    peer.set_graph_message_times(
        "preview-planning",
        Some("2026-11-11T03:00:00.000000002Z"),
        Some("2026-11-11T02:59:00Z"),
        false,
    );
    peer.set_graph_message_times(
        "preview-notes",
        Some("2026-11-10T01:00:00Z"),
        Some("2026-11-11T04:00:00Z"),
        true,
    );
    for n in 0..25 {
        let id = format!("preview-order-{n:02}");
        peer.add_graph_message(&id, &format!("日常邮件排序样本 {n:02}（模拟）"));
        let time = format!("2026-11-{:02}T01:00:00Z", 1 + n % 9);
        peer.set_graph_message_times(&id, if n >= 23 { None } else { Some(&time) }, None, false);
    }
    let mut command = f.command();
    peer.configure(&mut command);
    let inbound_token = crate::support::random_hex();
    command
        .env("PERSONAL_HUB_BIND", format!("127.0.0.1:{port}"))
        .env(
            "PERSONAL_HUB_MAIL_INBOUND_DOMAINS",
            "example.test,other.test",
        )
        .env("PERSONAL_HUB_MAIL_INBOUND_TOKEN", &inbound_token)
        .env(
            "PERSONAL_HUB_MAIL_GRAPH_REDIRECT_URI",
            format!("http://127.0.0.1:{port}/mail/oauth/callback"),
        )
        .env(
            "PERSONAL_HUB_MAIL_GMAIL_REDIRECT_URI",
            format!("http://127.0.0.1:{port}/mail/oauth/callback"),
        )
        .env_remove("PERSONAL_HUB_PUBLIC_ORIGIN");
    let mut s = Server::start_command(&f, command);
    let h = browser(&f, &s, &key);
    let created = call(
        &f,
        &s,
        &h,
        "POST",
        "/mail/accounts",
        Some(&json!({
            "request_id":"preview-create-mailbox", "id":"preview-outlook", "base_version":0,
            "provider":"graph", "config_id":"graph", "label":"工作邮箱（模拟）"
        })),
    );
    assert_eq!(created.status, 200, "{}", created.body);
    graph_connect(&f, &s, &h, &peer, "preview-outlook", json!({}));
    let synced = operation(&f, &s, &h, "preview-mail-sync", "preview-outlook");
    assert_eq!(synced["state"], "complete", "{synced}");
    create_account(&f, &s, &h, "preview-gmail", "gmail", "gmail");
    gmail::connect(&f, &s, &h, &peer, "preview-gmail");
    peer.gmail_labels("gm4", vec!["TRASH", "UNREAD"]);
    peer.gmail_labels("gm5", vec!["SENT", "Label_personal"]);
    let gmail_synced = operation(&f, &s, &h, "preview-gmail-sync", "preview-gmail");
    assert_eq!(gmail_synced["state"], "complete", "{gmail_synced}");
    peer.add_graph_message("preview-new", "本周计划已更新（模拟）");
    inbound::seed_mailboxes(&f, &s, &h, &inbound_token);
    crate::support::ui_browser_seed::seed(&f, &s, &h);
    println!("UI_BROWSER_URL=http://127.0.0.1:{port}");
    println!("UI_BROWSER_DIRECTORY={}", f.directory.path().display());
    let key_file = f.header("ui-owner.key", &key);
    println!("UI_BROWSER_KEY_FILE={}", key_file.display());
    let invite = f
        .command()
        .env("PERSONAL_HUB_BIND", &s.address)
        .args(["entry", "invite"])
        .output()
        .unwrap();
    assert!(invite.status.success());
    let link = f.header(
        "ui-invite.url",
        std::str::from_utf8(&invite.stdout).unwrap(),
    );
    println!("UI_BROWSER_INVITE_FILE={}", link.display());
    println!("UI_BROWSER_PROVIDER_ORIGIN={}", peer.origin());
    println!("UI_BROWSER_READY=1; synthetic Graph and Gmail accounts and received messages");
    while !stop_file.exists() {
        thread::sleep(Duration::from_millis(200));
    }
    peer.assert_clean();
    s.stop();
    drop(s);
    drop(peer);
    drop(f);
    println!("UI_BROWSER_CLEANED=1");
}
