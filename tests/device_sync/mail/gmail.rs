use super::*;
use crate::support::mail_provider::{GMAIL_ATTACHMENT, MailProvider};

pub(super) fn connect(f: &Fixture, s: &Server, h: &Path, peer: &MailProvider, id: &str) -> String {
    let body = json!({});
    let response = call(
        f,
        s,
        h,
        "POST",
        &format!("/mail/accounts/{id}/oauth/start"),
        Some(&body),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    let url = reqwest::Url::parse(response.body["authorization_url"].as_str().unwrap()).unwrap();
    assert_eq!(url.origin().ascii_serialization(), peer.origin());
    let query: HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(
        query["scope"],
        "https://www.googleapis.com/auth/gmail.readonly"
    );
    assert_eq!(query["code_challenge_method"], "S256");
    assert!(!url.as_str().contains("isolated-gmail-secret"));
    let consent = request(
        f,
        peer.origin().trim_start_matches("http://"),
        None,
        "GET",
        &format!("{}?{}", url.path(), url.query().unwrap()),
        None,
    );
    assert_eq!(consent.status, 302);
    let callback = format!(
        "/mail/oauth/callback?state={}&code=isolated-gmail-code",
        query["state"]
    );
    let result = request(f, &s.address, None, "GET", &callback, None);
    assert_eq!(result.status, 303);
    let target = "/mail?authorization=complete";
    assert!(
        result.headers.contains(&format!("location: {target}")),
        "{}",
        result.headers
    );
    assert!(!result.headers.contains(&query["state"]));
    assert!(!result.headers.contains("isolated-gmail-code"));
    assert_eq!(object(f, s, h, "accounts", id)["data"]["status"], "ready");
    callback
}

fn sync(f: &Fixture, s: &Server, h: &Path, id: &str) -> Value {
    let result = operation(f, s, h, id, "gmail");
    assert_eq!(result["state"], "complete", "{result}");
    result
}

fn folder(f: &Fixture, remote: &str) -> String {
    f.connection().query_row("SELECT object_id FROM mail_remote_ids WHERE account_id='gmail' AND kind='folder' AND remote_id=?1",[remote],|r|r.get(0)).unwrap()
}

#[test]
fn mail_gmail_oauth_pagination_labels_raw_and_history_recovery() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = MailProvider::start();
    let mut s = start(&f, &peer);
    let h = browser(&f, &s, &key);
    create_account(&f, &s, &h, "gmail", "gmail", "gmail");
    let callback = connect(&f, &s, &h, &peer, "gmail");
    let replay = request(&f, &s.address, None, "GET", &callback, None);
    assert!(
        replay
            .headers
            .contains("location: /mail?authorization=failed")
    );
    peer.gmail_expire_page();
    sync(&f, &s, &h, "gmail-initial");
    assert!(peer.refresh_count() >= 2);
    assert_eq!(
        f.count("SELECT count(*) FROM mail_objects WHERE kind='message'"),
        5
    );
    let id = source_object(&f, "gmail", "gm1");
    let message = object(&f, &s, &h, "messages", &id);
    assert_eq!(message["data"]["thread_id"], "thread-one");
    assert_eq!(message["data"]["folder_ids"].as_array().unwrap().len(), 4);
    assert_eq!(message["data"]["content_complete"], true);
    assert_eq!(
        message["data"]["reply_to"][0]["address"],
        "reply@example.test"
    );
    let hash = message["data"]["attachments"][0]["blob"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(f.count("SELECT count(*) FROM mail_parts"), 1);
    assert_eq!(
        f.connection()
            .query_row(
                "SELECT count(*) FROM mail_blobs WHERE hash=?1",
                [&hash],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
    assert_eq!(
        call(&f, &s, &h, "GET", &format!("/mail/blobs/{hash}"), None).bytes,
        GMAIL_ATTACHMENT
    );
    let mime = bytes(&f, message["data"]["mime"]["hash"].as_str().unwrap());
    let parsed = mail_parser::MessageParser::default().parse(&mime).unwrap();
    assert_eq!(parsed.message_id(), Some("gm1@example.test"));
    assert!(parsed.body_text(0).unwrap().contains("complete body 1"));

    assert_eq!(message["data"]["is_read"], false);
    assert_eq!(message["data"]["local"]["read"], false);
    assert!(
        message["data"]["folder_ids"]
            .as_array()
            .unwrap()
            .contains(&json!(folder(&f, "Label_work")))
    );
    annotate(
        &f,
        &s,
        &h,
        &message,
        json!({"read":false,"tags":["保留"],"archived":true,"links":[]}),
    );
    peer.gmail_labels("gm1", vec!["INBOX", "Label_work"]);
    peer.gmail_delete("gm2");
    peer.gmail_labels("gm3", vec!["SENT", "Label_personal"]);
    peer.gmail_labels("gm4", vec!["INBOX"]);
    peer.gmail_labels("gm5", vec!["TRASH"]);
    sync(&f, &s, &h, "gmail-incremental");
    assert_eq!(
        object(&f, &s, &h, "messages", &source_object(&f, "gmail", "gm2"))["data"]["remote_missing"],
        true
    );
    peer.gmail_expire_history();
    sync(&f, &s, &h, "gmail-history-expired");

    let current = object(&f, &s, &h, "messages", &id);
    assert_eq!(current["data"]["is_read"], true);
    assert_eq!(
        current["data"]["local"],
        json!({"read":false,"tags":["保留"],"archived":true,"links":[]})
    );
    assert_eq!(
        bytes(&f, current["data"]["mime"]["hash"].as_str().unwrap()),
        mime
    );
    assert_eq!(
        f.count("SELECT count(*) FROM mail_objects WHERE kind='message'"),
        5
    );
    let cursor = || {
        f.connection()
            .query_row(
                "SELECT cursor_json FROM mail_cursors WHERE account_id='gmail' AND scope='gmail'",
                [],
                |r| r.get::<_, String>(0),
            )
            .unwrap()
    };
    let initial = cursor();
    for (index, history) in [
        json!([{"id":"2","messages":{"id":"gm1"}}]),
        json!([{"id":"2","labelsRemoved":{"message":{"id":"gm1"}}}]),
        json!(["broken history record"]),
    ]
    .into_iter()
    .enumerate()
    {
        peer.gmail_history_response(json!({"history":history,"historyId":"999"}));
        let result = operation(&f, &s, &h, &format!("bad-history-{index}"), "gmail");
        assert_eq!(
            result["state"], "failed",
            "malformed history was accepted: {result}"
        );
        assert_eq!(result["error"], "mail_invalid_remote_response");
        assert_eq!(
            cursor(),
            initial,
            "malformed history consumed the durable cursor"
        );
        sync(&f, &s, &h, &format!("recovered-history-{index}"));
        assert_eq!(cursor(), initial);
    }
    s.stop();
    let before = mail_rows(&f);
    let backup = f.directory.path().join("gmail-backup");
    backup_ok(&f, "create", &f.db, Some(&backup));
    backup_ok(&f, "check", &backup, None);
    let restored = restore_fixture(&backup, "gmail-restored");
    assert_eq!(mail_rows(&restored), before);
    let owner = restored.add("download");
    let mut server = Server::start(&restored);
    assert_eq!(
        call(
            &restored,
            &server,
            &owner,
            "GET",
            &format!("/mail/blobs/{hash}"),
            None
        )
        .bytes,
        GMAIL_ATTACHMENT
    );
    server.stop();
    check_pruned_backup(&f);
    peer.assert_clean();
}

#[test]
fn mail_gmail_native_callback_revocation_reauthorization_and_restart() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = MailProvider::start();
    let mut s = start(&f, &peer);
    let login = key_login(&f, &s, &key, None, true);
    let h = program_header(&f, &login);
    let mut app = ModuleReplica::open(&f, &s, h, "mail");
    app.sync(&f, &s, 1);
    create_account(&f, &s, &app.header, "gmail", "gmail", "gmail");
    let bad = call(
        &f,
        &s,
        &app.header,
        "POST",
        "/mail/accounts/gmail/oauth/start",
        Some(&json!({"return_to":"https://evil.invalid"})),
    );
    assert_eq!(bad.status, 400);
    connect(&f, &s, &app.header, &peer, "gmail");
    sync(&f, &s, &app.header, "gmail-native-sync");
    let cursor_before = f.rows("SELECT cursor_json FROM mail_cursors ORDER BY account_id,scope");
    peer.gmail_labels("gm1", vec!["INBOX", "Label_personal"]);
    peer.gmail_revoke_on_message();
    let failed = operation(&f, &s, &app.header, "gmail-revoked", "gmail");
    assert_eq!(failed["state"], "failed");
    assert_eq!(
        f.rows("SELECT cursor_json FROM mail_cursors ORDER BY account_id,scope"),
        cursor_before
    );
    assert_eq!(
        object(&f, &s, &app.header, "accounts", "gmail")["data"]["status"],
        "expired"
    );
    connect(&f, &s, &app.header, &peer, "gmail");
    let resumed = sync(&f, &s, &app.header, "gmail-after-reauthorization");
    s.stop();
    let mut restarted = start(&f, &peer);
    app.sync(&f, &restarted, 1);
    assert_eq!(sync_status(&f, &restarted, &app.header, "gmail"), resumed);
    let before_restart_pull =
        f.rows("SELECT cursor_json FROM mail_cursors ORDER BY account_id,scope");
    let actor = f
        .rows("SELECT actor_id FROM mail_sync_runs WHERE request_id='gmail-after-reauthorization'");
    restarted.stop();
    f.connection().execute("INSERT INTO mail_sync_runs(actor_id,request_id,account_id,generation,started_at,state) VALUES(?1,'interrupted','gmail',?2,unixepoch(),'running')",
        (&actor[0],f.generation())).unwrap();
    let mut restarted = start(&f, &peer);
    assert_eq!(
        sync_status(&f, &restarted, &app.header, "gmail")["state"],
        "interrupted"
    );
    assert_eq!(
        f.rows("SELECT cursor_json FROM mail_cursors ORDER BY account_id,scope"),
        before_restart_pull
    );
    let replay = trigger(&f, &restarted, &app.header, "interrupted", "gmail");
    assert_eq!(
        trigger(&f, &restarted, &app.header, "interrupted", "gmail"),
        replay
    );
    assert_eq!(
        sync_status(&f, &restarted, &app.header, "gmail")["state"],
        "interrupted"
    );
    sync(&f, &restarted, &app.header, "gmail-after-restart");
    assert_eq!(
        f.count("SELECT count(*) FROM mail_objects WHERE kind='message'"),
        5
    );
    let logs = fs::read_to_string(&restarted.log).unwrap();
    for secret in [
        "isolated-gmail-access",
        "isolated-gmail-refresh",
        "isolated-gmail-secret",
    ] {
        assert!(!logs.contains(secret));
    }
    let encrypted = f
        .rows("SELECT encrypted_json FROM mail_credentials")
        .join("");
    assert!(
        !encrypted.contains("isolated-gmail-access")
            && !encrypted.contains("isolated-gmail-refresh")
    );
    restarted.stop();
    peer.assert_clean();
}

#[test]
fn mail_gmail_isolates_single_message_error_without_advancing_cursor() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = MailProvider::start();
    let mut s = start(&f, &peer);
    let h = browser(&f, &s, &key);
    create_account(&f, &s, &h, "gmail", "gmail", "gmail");
    connect(&f, &s, &h, &peer, "gmail");

    peer.fail_next_refresh();
    let temporary = operation(&f, &s, &h, "gmail-transient-refresh", "gmail");
    assert_eq!(temporary["error"], "mail_remote_failure");
    assert_eq!(
        object(&f, &s, &h, "accounts", "gmail")["data"]["status"],
        "ready"
    );
    peer.gmail_fail_message("gm2", 500);
    let partial = operation(&f, &s, &h, "gmail-partial-fail", "gmail");
    assert_eq!(partial["state"], "failed", "{partial}");
    assert_eq!(partial["error"], "mail_remote_failure");
    assert_eq!(
        object(&f, &s, &h, "accounts", "gmail")["data"]["status"],
        "ready"
    );
    assert_eq!(
        f.count("SELECT count(*) FROM mail_objects WHERE kind='message'"),
        4
    );
    assert_eq!(
        f.count("SELECT count(*) FROM mail_cursors WHERE account_id='gmail'"),
        0
    );

    peer.gmail_fail_message("gm2", 413);
    assert_eq!(sync(&f, &s, &h, "gmail-poison")["state"], "complete");
    assert_eq!(
        f.count("SELECT count(*) FROM mail_cursors WHERE account_id='gmail'"),
        1
    );
    peer.gmail_clear_message_failure("gm2");
    peer.gmail_expire_history();
    let recovered = sync(&f, &s, &h, "gmail-partial-recover");
    assert_eq!(recovered["state"], "complete", "{recovered}");
    assert_eq!(
        f.count("SELECT count(*) FROM mail_objects WHERE kind='message'"),
        5
    );
    assert_eq!(
        f.count("SELECT count(*) FROM mail_cursors WHERE account_id='gmail' AND scope='gmail'"),
        1
    );

    s.stop();
    peer.assert_clean();
}
