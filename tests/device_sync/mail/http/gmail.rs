use super::*;
use crate::support::mail_provider::GMAIL_ATTACHMENT;

pub(super) fn connect(
    f: &Fixture,
    s: &Server,
    h: &Path,
    peer: &MailProvider,
    id: &str,
    android: bool,
) -> String {
    let body = if android {
        json!({"return_to":"android_mail"})
    } else {
        json!({})
    };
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
        "https://www.googleapis.com/auth/gmail.modify"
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
    let target = if android {
        "dev.personalhub.mail://oauth/complete?authorization=complete"
    } else {
        "/mail?authorization=complete"
    };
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
    let result = operation(f, s, h, id, "gmail", json!({"type":"sync"}));
    assert_eq!(result["data"]["state"], "confirmed", "{result}");
    result
}
fn folder(f: &Fixture, remote: &str) -> String {
    f.connection().query_row("SELECT object_id FROM mail_remote_ids WHERE account_id='gmail' AND kind='folder' AND remote_id=?1",[remote],|r|r.get(0)).unwrap()
}
#[test]
fn mail_gmail_oauth_pagination_labels_raw_drafts_send_and_history_recovery() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = MailProvider::start();
    let mut s = start(&f, &peer);
    let h = browser(&f, &s, &key);
    create_account(&f, &s, &h, "gmail", "gmail", "gmail");
    let callback = connect(&f, &s, &h, &peer, "gmail", false);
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
    let mut message = object(&f, &s, &h, "messages", &id);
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
    assert_eq!(bytes(&f, &hash), GMAIL_ATTACHMENT);
    assert_eq!(
        call(&f, &s, &h, "GET", &format!("/mail/blobs/{hash}"), None).bytes,
        GMAIL_ATTACHMENT
    );
    let mime = bytes(&f, message["data"]["mime"]["hash"].as_str().unwrap());
    let parsed = mail_parser::MessageParser::default().parse(&mime).unwrap();
    assert_eq!(parsed.message_id(), Some("gm1@example.test"));
    assert!(parsed.body_text(0).unwrap().contains("complete body 1"));
    let read = operation(
        &f,
        &s,
        &h,
        "gmail-read",
        "gmail",
        json!({"type":"set_read","message_id":id,"source_version":message["version"],"is_read":true}),
    );
    assert_eq!(read["data"]["state"], "confirmed", "{read}");
    message = object(&f, &s, &h, "messages", &id);
    assert_eq!(message["data"]["is_read"], true);
    let add = operation(
        &f,
        &s,
        &h,
        "gmail-label",
        "gmail",
        json!({"type":"move","message_id":id,"source_version":message["version"],"folder_id":folder(&f,"Label_personal")}),
    );
    assert_eq!(add["data"]["state"], "confirmed", "{add}");
    message = object(&f, &s, &h, "messages", &id);
    assert!(
        message["data"]["folder_ids"]
            .as_array()
            .unwrap()
            .contains(&json!(folder(&f, "Label_work")))
    );
    assert!(
        message["data"]["folder_ids"]
            .as_array()
            .unwrap()
            .contains(&json!(folder(&f, "Label_personal")))
    );
    let archive = operation(
        &f,
        &s,
        &h,
        "gmail-archive",
        "gmail",
        json!({"type":"move","message_id":id,"source_version":message["version"],"folder_id":folder(&f,"ALL_MAIL")}),
    );
    assert_eq!(archive["data"]["state"], "confirmed", "{archive}");
    message = object(&f, &s, &h, "messages", &id);
    assert!(
        !message["data"]["folder_ids"]
            .as_array()
            .unwrap()
            .contains(&json!(folder(&f, "INBOX")))
    );
    assert_eq!(message["data"]["local"]["archived"], false);
    let trashed = operation(
        &f,
        &s,
        &h,
        "gmail-trash",
        "gmail",
        json!({"type":"delete","message_id":id,"source_version":message["version"]}),
    );
    assert_eq!(trashed["data"]["state"], "confirmed", "{trashed}");
    message = object(&f, &s, &h, "messages", &id);
    assert!(!message["data"]["remote_missing"].as_bool().unwrap());
    assert!(
        message["data"]["folder_ids"]
            .as_array()
            .unwrap()
            .contains(&json!(folder(&f, "TRASH")))
    );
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

    let source = source_object(&f, "gmail", "gm3");
    let mut data = draft_data("gmail", "Re: Gmail 3 — 合成邮件");
    data["mode"] = json!("reply_all");
    data["source_message_id"] = json!(source);
    data["cc"] = json!([{"name":"抄送","address":"copy@example.test"}]);
    data["bcc"] = json!([{"name":"密送","address":"private@example.test"}]);
    data["attachments"] = json!([{"hash":hash,"name":"gmail-source.bin","content_type":"application/octet-stream","bytes":GMAIL_ATTACHMENT.len()}]);
    draft(&f, &s, &h, "gmail-reply", data);
    let saved = operation(
        &f,
        &s,
        &h,
        "gmail-save",
        "gmail",
        json!({"type":"save_draft","draft_id":"gmail-reply","draft_version":1}),
    );
    assert_eq!(saved["data"]["state"], "confirmed", "{saved}");
    let sent = operation(
        &f,
        &s,
        &h,
        "gmail-send",
        "gmail",
        json!({"type":"send","draft_id":"gmail-reply","draft_version":1,"retry_of":null,"duplicate_warning_ack":false}),
    );
    assert_eq!(sent["data"]["state"], "accepted", "{sent}");
    assert_eq!(
        saved["data"]["remote_draft_id"],
        sent["data"]["remote_draft_id"]
    );
    assert_eq!(peer.send_count(), 1);
    let mime = peer.gmail_last_sent();
    let parsed = mail_parser::MessageParser::default().parse(&mime).unwrap();
    assert!(parsed.cc().unwrap().contains("copy@example.test"));
    assert!(parsed.bcc().unwrap().contains("private@example.test"));
    assert_eq!(
        parsed.in_reply_to().unwrap().iter().collect::<Vec<_>>(),
        vec!["gm3@example.test"]
    );
    assert_eq!(
        parsed.attachments().next().unwrap().decoded().as_ref(),
        GMAIL_ATTACHMENT
    );
    sync(&f, &s, &h, "gmail-sent-sync");
    assert_eq!(
        object(&f, &s, &h, "operations", "gmail-send")["data"]["state"],
        "confirmed"
    );
    let duplicate = call(
        &f,
        &s,
        &h,
        "POST",
        "/mail/operations",
        Some(
            &json!({"request_id":"gmail-duplicate","id":"gmail-duplicate","base_version":0,"account_id":"gmail","action":{"type":"send","draft_id":"gmail-reply","draft_version":1,"retry_of":null,"duplicate_warning_ack":false},"confirm":true}),
        ),
    );
    assert!(!matches!(duplicate.status, 200 | 202));
    assert_eq!(peer.send_count(), 1);
    s.stop();
    let before = mail_rows(&f);
    let backup = f.directory.path().join("gmail-backup");
    backup_ok(&f, "create", &f.db, Some(&backup));
    backup_ok(&f, "check", &backup, None);
    let restored = restore_fixture(&backup, "gmail-restored");
    assert_eq!(mail_rows(&restored), before);
    assert_eq!(bytes(&restored, &hash), GMAIL_ATTACHMENT);
    peer.assert_clean();
}

#[test]
fn mail_gmail_native_callback_revocation_unknown_send_and_restart_never_resend() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = MailProvider::start();
    let mut s = start(&f, &peer);
    let login = module_login(&f, &s, &key, "mail", None);
    let h = module_header(&f, &login);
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
    connect(&f, &s, &app.header, &peer, "gmail", true);
    sync(&f, &s, &app.header, "gmail-native-sync");
    let cursor_before = f.rows("SELECT cursor_json FROM mail_cursors ORDER BY account_id,scope");
    peer.gmail_labels("gm1", vec!["INBOX", "Label_personal"]);
    peer.gmail_revoke_on_message();
    let failed = operation(
        &f,
        &s,
        &app.header,
        "gmail-revoked",
        "gmail",
        json!({"type":"sync"}),
    );
    assert_eq!(failed["data"]["state"], "failed");
    assert_eq!(
        f.rows("SELECT cursor_json FROM mail_cursors ORDER BY account_id,scope"),
        cursor_before
    );
    assert_eq!(
        object(&f, &s, &app.header, "accounts", "gmail")["data"]["status"],
        "expired"
    );
    connect(&f, &s, &app.header, &peer, "gmail", true);
    draft(
        &f,
        &s,
        &app.header,
        "gmail-unknown",
        draft_data("gmail", "Unknown response"),
    );
    peer.drop_next_send();
    let result = operation(
        &f,
        &s,
        &app.header,
        "gmail-unknown-send",
        "gmail",
        json!({"type":"send","draft_id":"gmail-unknown","draft_version":1,"retry_of":null,"duplicate_warning_ack":false}),
    );
    assert_eq!(result["data"]["state"], "unknown", "{result}");
    assert_eq!(peer.send_count(), 1);
    s.stop();
    let mut restarted = start(&f, &peer);
    assert_eq!(
        object(
            &f,
            &restarted,
            &app.header,
            "operations",
            "gmail-unknown-send"
        )["data"]["state"],
        "unknown"
    );
    assert_eq!(peer.send_count(), 1);
    app.sync(&f, &restarted, 1);
    assert_eq!(peer.send_count(), 1);
    let replay = call(
        &f,
        &restarted,
        &app.header,
        "POST",
        "/mail/operations/gmail-unknown-send/execute",
        Some(&json!({"request_id":"execute-gmail-unknown-send","base_version":1,"confirm":true})),
    );
    assert_eq!(replay.status, 200);
    assert_eq!(peer.send_count(), 1);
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
fn mail_gmail_malformed_history_never_advances_cursor() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = MailProvider::start();
    let mut s = start(&f, &peer);
    let h = browser(&f, &s, &key);
    create_account(&f, &s, &h, "gmail", "gmail", "gmail");
    connect(&f, &s, &h, &peer, "gmail", false);
    sync(&f, &s, &h, "valid-initial");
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
        let result = operation(
            &f,
            &s,
            &h,
            &format!("bad-history-{index}"),
            "gmail",
            json!({"type":"sync"}),
        );
        assert_eq!(
            result["data"]["state"], "failed",
            "malformed history was accepted: {result}"
        );
        assert_eq!(result["data"]["error"], "mail_invalid_remote_response");
        assert_eq!(
            cursor(),
            initial,
            "malformed history consumed the durable cursor"
        );
        sync(&f, &s, &h, &format!("recovered-history-{index}"));
        assert_eq!(cursor(), initial);
    }
    peer.assert_clean();
    s.stop();
}
