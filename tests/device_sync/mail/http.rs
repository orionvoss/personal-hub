use super::*;
use crate::support::mail_provider::{CLOUD_PASSWORD, GRAPH_ATTACHMENT, GRAPH_MIME, MailProvider};
mod browser_fixture;
mod cloud_recovery;
mod gmail;
mod graph_recovery;
mod hosted;
mod ordering;
mod program_authorization;
mod recipients;

fn start(f: &Fixture, peer: &MailProvider) -> Server {
    let mut command = f.command();
    peer.configure(&mut command);
    Server::start_command(f, command)
}
fn browser(f: &Fixture, s: &Server, key: &str) -> PathBuf {
    let login = key_login(f, s, key, None, false);
    let cookie = cookie_header(f, &login, true, None);
    let client = call(f, s, &cookie, "POST", "/auth/client", Some(&Value::Null));
    assert_eq!(client.status, 200);
    cookie_header(f, &login, true, Some(&client.body["client"]))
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
fn cloud_connect(f: &Fixture, s: &Server, h: &Path, id: &str, remote: &str) {
    let auth = call(
        f,
        s,
        h,
        "POST",
        &format!("/mail/accounts/{id}/cloud/authorize"),
        Some(&json!({"email":"owner@example.test","password":CLOUD_PASSWORD})),
    );
    assert_eq!(auth.status, 200, "{}", auth.body);
    assert_eq!(auth.body["accounts"].as_array().unwrap().len(), 2);
    let selected = call(
        f,
        s,
        h,
        "POST",
        &format!("/mail/accounts/{id}/cloud/select"),
        Some(&json!({"ticket":auth.body["ticket"],"remote_account_id":remote})),
    );
    assert_eq!(selected.status, 200, "{}", selected.body);
    assert_eq!(selected.body["mail"]["data"]["status"], "ready");
}
fn object(f: &Fixture, s: &Server, h: &Path, kind: &str, id: &str) -> Value {
    let r = call(f, s, h, "GET", &format!("/mail/{kind}/{id}"), None);
    assert_eq!(r.status, 200, "{}", r.body);
    r.body["mail"].clone()
}
fn operation(f: &Fixture, s: &Server, h: &Path, id: &str, account: &str, action: Value) -> Value {
    let queued = call(
        f,
        s,
        h,
        "POST",
        "/mail/operations",
        Some(
            &json!({"request_id":format!("queue-{id}"),"id":id,"base_version":0,"account_id":account,"action":action,"confirm":true}),
        ),
    );
    assert_eq!(queued.status, 200, "{}", queued.body);
    let started = call(
        f,
        s,
        h,
        "POST",
        &format!("/mail/operations/{id}/execute"),
        Some(&json!({"request_id":format!("execute-{id}"),"base_version":1,"confirm":true})),
    );
    assert_eq!(started.status, 200, "{}", started.body);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let result = object(f, s, h, "operations", id);
        if !matches!(
            result["data"]["state"].as_str(),
            Some("queued" | "in_flight")
        ) {
            return result;
        }
        assert!(Instant::now() < deadline, "mail operation timed out: {id}");
        thread::sleep(Duration::from_millis(30));
    }
}
fn draft_data(account: &str, subject: &str) -> Value {
    json!({"account_id":account,"mode":"new","source_message_id":null,"to":[{"name":"Synthetic recipient","address":"recipient@example.test"}],"cc":[],"bcc":[],"subject":subject,"body_text":"Explicit synthetic outgoing message","attachments":[],"tags":[],"links":[]})
}
fn draft(f: &Fixture, s: &Server, h: &Path, id: &str, data: Value) {
    let result = call(
        f,
        s,
        h,
        "POST",
        "/mail/drafts",
        Some(&json!({"request_id":format!("create-{id}"),"id":id,"base_version":0,"data":data})),
    );
    assert_eq!(result.status, 200, "{}", result.body);
}
fn source_object(f: &Fixture, account: &str, remote: &str) -> String {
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
     "SELECT json_array(sequence,device_id,mail_id,version,deleted,mail_data) FROM sync_changes WHERE entity_type='mail' ORDER BY sequence",
     "SELECT json_array(device_id,request_id,request_json,response_status,response_json,reference_sequence,rule_version) FROM mail_requests ORDER BY device_id,request_id",
     "SELECT json_array(id,observation_json,response_json,reference_sequence) FROM mail_effect_receipts ORDER BY id",
     "SELECT json_array(hash,byte_length,hex(bytes)) FROM mail_blobs ORDER BY hash"].map(|sql|f.rows(sql)).to_vec()
}

#[test]
fn mail_graph_formal_oauth_delta_content_draft_and_uncertain_send_restart() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = MailProvider::start();
    let mut s = start(&f, &peer);
    let h = browser(&f, &s, &key);
    create_account(&f, &s, &h, "outlook", "graph", "graph");
    let auth = call(
        &f,
        &s,
        &h,
        "POST",
        "/mail/accounts/outlook/oauth/start",
        Some(&json!({})),
    );
    assert_eq!(auth.status, 200, "{}", auth.body);
    let authorize = reqwest::Url::parse(auth.body["authorization_url"].as_str().unwrap()).unwrap();
    assert_eq!(authorize.origin().ascii_serialization(), peer.origin());
    let query: HashMap<_, _> = authorize.query_pairs().into_owned().collect();
    assert_eq!(query["code_challenge_method"], "S256");
    assert_eq!(query["code_challenge"].len(), 43);
    // The isolated authorization endpoint checks the verifier against this challenge
    // when the production callback exchanges the code at its token endpoint.
    let consent = request(
        &f,
        peer.origin().trim_start_matches("http://"),
        None,
        "GET",
        &format!("{}?{}", authorize.path(), authorize.query().unwrap()),
        None,
    );
    assert_eq!(consent.status, 302);
    let callback = format!(
        "/mail/oauth/callback?state={}&code=isolated-code",
        query["state"]
    );
    let connected = request(&f, &s.address, None, "GET", &callback, None);
    assert_eq!(connected.status, 303);
    assert!(
        connected
            .headers
            .contains("location: /mail?authorization=complete")
    );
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
    let synced = operation(&f, &s, &h, "graph-sync", "outlook", json!({"type":"sync"}));
    assert_eq!(synced["data"]["state"], "confirmed", "{synced}");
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
    let synced = operation(
        &f,
        &s,
        &h,
        "graph-incremental",
        "outlook",
        json!({"type":"sync"}),
    );
    assert_eq!(synced["data"]["state"], "confirmed");
    assert_eq!(
        f.count("SELECT count(*) FROM mail_objects WHERE kind='message'"),
        4
    );

    draft(&f, &s, &h, "graph-draft", recipients::bcc_only("outlook"));
    recipients::legacy_rejection_remains_cached(&f, &s, &h);
    let saved = operation(
        &f,
        &s,
        &h,
        "graph-save",
        "outlook",
        json!({"type":"save_draft","draft_id":"graph-draft","draft_version":1}),
    );
    assert_eq!(saved["data"]["state"], "confirmed", "{saved}");
    let remote = saved["data"]["remote_draft_id"].clone();
    assert!(remote.as_str().is_some());
    recipients::assert_graph_recipients(&f, remote.as_str().unwrap());
    let sent = operation(
        &f,
        &s,
        &h,
        "graph-send",
        "outlook",
        json!({"type":"send","draft_id":"graph-draft","draft_version":1,"retry_of":null,"duplicate_warning_ack":false}),
    );
    assert!(
        matches!(
            sent["data"]["state"].as_str(),
            Some("accepted" | "confirmed")
        ),
        "{sent}"
    );
    assert_eq!(sent["data"]["remote_draft_id"], remote);
    assert_eq!(peer.send_count(), 1);
    assert_eq!(
        f.count("SELECT rule_version FROM mail_requests WHERE request_id='queue-graph-send'"),
        3
    );
    draft(
        &f,
        &s,
        &h,
        "unknown-draft",
        draft_data("outlook", "Synthetic response loss"),
    );
    peer.drop_next_send();
    let unknown = operation(
        &f,
        &s,
        &h,
        "unknown-send",
        "outlook",
        json!({"type":"send","draft_id":"unknown-draft","draft_version":1,"retry_of":null,"duplicate_warning_ack":false}),
    );
    assert_eq!(unknown["data"]["state"], "unknown", "{unknown}");
    assert_eq!(peer.send_count(), 2);
    s.stop();
    let mut restarted = start(&f, &peer);
    assert_eq!(
        object(&f, &restarted, &h, "operations", "unknown-send")["data"]["state"],
        "unknown"
    );
    assert_eq!(peer.send_count(), 2);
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
    peer.assert_clean();
}

#[test]
fn mail_cloud_paging_account_identity_draft_conflict_and_blob_backup_upgrade() {
    let mut f = Fixture::new();
    let key = owner_key(&f, "init");
    let old_header = f.add("mail-old-client");
    let mut old_server = Server::start(&f);
    assert_eq!(
        push(
            &f,
            &old_server,
            &old_header,
            &put("pre-mail", "old-record", 0, "Historical record retained")
        )
        .status,
        200
    );
    old_server.stop();
    let legacy_rows=f.rows("SELECT json_array(sequence,record_id,version,deleted,content,device_id) FROM sync_changes WHERE entity_type='record' ORDER BY sequence");
    let legacy_receipts=f.rows("SELECT json_array(device_id,request_id,request_json,response_status,response_json) FROM sync_requests ORDER BY device_id,request_id");
    let old = f.directory.path().join("schema18.sqlite3");
    schema_sixteen_copy(&f, &old);
    let c = Connection::open(&old).unwrap();
    c.execute_batch(include_str!("../../../migrations/0017_recurring_todos.sql"))
        .unwrap();
    c.execute_batch(include_str!("../../../migrations/0018_vault.sql"))
        .unwrap();
    c.pragma_update(None, "user_version", 18).unwrap();
    c.close().unwrap();
    f.db = old;
    let peer = MailProvider::start();
    let mut s = start(&f, &peer);
    assert_eq!(f.count("PRAGMA user_version"), 23);
    assert_eq!(f.rows("SELECT json_array(sequence,record_id,version,deleted,content,device_id) FROM sync_changes WHERE entity_type='record' ORDER BY sequence"),legacy_rows);
    assert_eq!(f.rows("SELECT json_array(device_id,request_id,request_json,response_status,response_json) FROM sync_requests ORDER BY device_id,request_id"),legacy_receipts);
    let h = browser(&f, &s, &key);
    for (id, remote) in [("cloud-one", "11"), ("cloud-two", "22")] {
        create_account(&f, &s, &h, id, "cloud_mail", peer.origin());
        cloud_connect(&f, &s, &h, id, remote);
        let synced = operation(
            &f,
            &s,
            &h,
            &format!("sync-{id}"),
            id,
            json!({"type":"sync"}),
        );
        assert_eq!(synced["data"]["state"], "confirmed", "{synced}");
    }
    recipients::cloud_still_rejects_bcc(&f, &s, &h);
    assert_eq!(
        f.count("SELECT count(*) FROM mail_objects WHERE kind='message'"),
        52
    );
    let first = source_object(&f, "cloud-one", "1");
    let second = source_object(&f, "cloud-two", "1");
    assert_ne!(first, second);
    let first = object(&f, &s, &h, "messages", &first);
    let second = object(&f, &s, &h, "messages", &second);
    assert_eq!(first["data"]["account_id"], "cloud-one");
    assert_eq!(second["data"]["account_id"], "cloud-two");
    assert_eq!(first["data"]["received_at"], "2026-11-10T01:02:03+00:00");
    assert_eq!(first["data"]["mime"], Value::Null);
    assert_eq!(first["data"]["content_complete"], true);
    let attachment = first["data"]["attachments"][0]["blob"].as_str().unwrap();
    assert_eq!(bytes(&f, attachment), b"Cloud 11: saved attachment bytes\0");
    draft(
        &f,
        &s,
        &h,
        "cloud-draft",
        draft_data("cloud-one", "Common draft"),
    );
    let right = browser(&f, &s, &key);
    let changed = draft_data("cloud-one", "Saved on left");
    let saved = call(
        &f,
        &s,
        &h,
        "PUT",
        "/mail/drafts/cloud-draft",
        Some(&json!({"request_id":"left-draft","base_version":1,"data":changed})),
    );
    assert_eq!(saved.status, 200);
    let conflict = call(
        &f,
        &s,
        &right,
        "PUT",
        "/mail/drafts/cloud-draft",
        Some(
            &json!({"request_id":"right-draft","base_version":1,"data":draft_data("cloud-one","Independent right draft")}),
        ),
    );
    assert_eq!(conflict.status, 409);
    assert_eq!(conflict.body["current"]["data"]["subject"], "Saved on left");
    assert_eq!(peer.send_count(), 0);
    let sent = operation(
        &f,
        &s,
        &h,
        "cloud-send",
        "cloud-one",
        json!({"type":"send","draft_id":"cloud-draft","draft_version":2,"retry_of":null,"duplicate_warning_ack":false}),
    );
    assert!(
        matches!(
            sent["data"]["state"].as_str(),
            Some("accepted" | "confirmed")
        ),
        "{sent}"
    );
    assert_eq!(peer.send_count(), 1);
    s.stop();
    let before = mail_rows(&f);
    let artifact = f.directory.path().join("cloud-complete-backup");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    let restored = restore_fixture(&artifact, "cloud-restored");
    assert_eq!(mail_rows(&restored), before);
    assert_eq!(
        bytes(&restored, attachment),
        b"Cloud 11: saved attachment bytes\0"
    );
    let damaged = f.directory.path().join("damaged-mail");
    fs::create_dir(&damaged).unwrap();
    copy_artifact_files(&artifact, &damaged);
    let c = Connection::open(damaged.join("database.sqlite3")).unwrap();
    c.execute(
        "UPDATE mail_blobs SET bytes=zeroblob(byte_length) WHERE hash=?1",
        [attachment],
    )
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
    peer.assert_clean();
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
