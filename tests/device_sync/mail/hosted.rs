//! Opt-in integration with the isolated normal Mox process and loopback SMTP peer.
//! No credentials or runtime paths from an ordinary development shell are reused.
use super::*;
use crate::support::mail_provider::MailProvider;
use std::io::{BufRead, BufReader};
use std::net::TcpStream;

const ATTACHMENT: &[u8] = b"Hub Mox roundtrip actual attachment\0\xff\r\n";

pub(super) fn runtime() -> PathBuf {
    assert_eq!(std::env::var("PHUB_TEST_MOX").as_deref(), Ok("1"));
    let path = PathBuf::from(std::env::var("PHUB_TEST_MOX_CONFIG").expect("isolated Mox config"));
    let path = path.canonicalize().unwrap();
    assert!(
        path.to_str()
            .unwrap()
            .starts_with("/tmp/personal-hub-hosted.")
    );
    assert_eq!(path.file_name().unwrap(), "mox.conf");
    path
}

pub(super) fn configure(command: &mut Command, peer: &MailProvider) {
    let path = runtime();
    peer.configure(command);
    command
        .env(
            "PERSONAL_HUB_MAIL_HOSTED_WEBAPI_BASE",
            "http://127.0.0.1:1080/webapi/v0/",
        )
        .env("PERSONAL_HUB_MAIL_HOSTED_IMAP_HOST", "127.0.0.1")
        .env("PERSONAL_HUB_MAIL_HOSTED_IMAP_PORT", "1143")
        .env("PERSONAL_HUB_MAIL_HOSTED_IMAP_TLS", "0")
        .env(
            "PERSONAL_HUB_MAIL_HOSTED_BINARY",
            path.parent().unwrap().join("mox"),
        )
        .env("PERSONAL_HUB_MAIL_HOSTED_CONFIG_FILE", path)
        .env("PERSONAL_HUB_MAIL_HOSTED_DOMAINS", "mailbox-fixture.test");
}

pub(super) fn identity() -> (String, String) {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let id = format!("hosted-{}-{stamp}", std::process::id());
    (id.clone(), format!("{id}@mailbox-fixture.test"))
}

pub(super) fn provision(f: &Fixture, s: &Server, h: &Path, id: &str, address: &str) -> Value {
    let created = call(
        f,
        s,
        h,
        "POST",
        "/mail/accounts",
        Some(
            &json!({"request_id":format!("create-{id}"),"id":id,"base_version":0,"provider":"hosted","config_id":"hosted","label":"自建邮箱（隔离）"}),
        ),
    );
    assert_eq!(created.status, 200, "{}", created.body);
    let occupied = call(
        f,
        s,
        h,
        "POST",
        &format!("/mail/accounts/{id}/hosted/provision"),
        Some(
            &json!({"request_id":format!("occupied-{id}"),"base_version":1,"address":"occupied@mailbox-fixture.test"}),
        ),
    );
    assert_eq!(occupied.status, 409, "{}", occupied.body);
    assert_eq!(occupied.body["error"], "mail_hosted_address_in_use");
    assert_eq!(f.count("SELECT count(*) FROM mail_hosted_provisions"), 0);
    let body = json!({"request_id":format!("provision-{id}"),"base_version":1,"address":address});
    let route = format!("/mail/accounts/{id}/hosted/provision");
    let created = call(f, s, h, "POST", &route, Some(&body));
    assert_eq!(created.status, 200, "{}", created.body);
    assert_eq!(created.body["mail"]["data"]["status"], "ready");
    let repeat = call(f, s, h, "POST", &route, Some(&body));
    assert_eq!(repeat.status, 200, "{}", repeat.body);
    assert_eq!(
        repeat.bytes, created.bytes,
        "same frozen provision replays its original receipt"
    );
    let mut changed = body;
    changed["address"] = json!("different@mailbox-fixture.test");
    assert_eq!(call(f, s, h, "POST", &route, Some(&changed)).status, 409);
    created.body["mail"].clone()
}

fn smtp_reply(input: &mut BufReader<TcpStream>, expected: u16) {
    loop {
        let mut line = String::new();
        assert_ne!(input.read_line(&mut line).unwrap(), 0, "SMTP peer closed");
        assert!(line.len() >= 4, "invalid SMTP response");
        assert_eq!(line[..3].parse::<u16>().unwrap(), expected, "{line}");
        if line.as_bytes()[3] != b'-' {
            break;
        }
    }
}

pub(super) fn incoming(address: &str) -> Vec<u8> {
    assert!(address.ends_with("@mailbox-fixture.test"));
    let mime = mail_builder::MessageBuilder::new()
        .from(("Synthetic sender", "sender@sender-fixture.test"))
        .to(address.to_owned())
        .subject("Hosted 原件与附件（隔离）")
        .message_id("hub-fixture-source@sender-fixture.test")
        .text_body("实际 SMTP 接收的正文。\nThis is a synthetic MIME source.")
        .attachment(
            "application/octet-stream",
            "hosted-source.bin",
            ATTACHMENT.to_vec(),
        )
        .write_to_vec()
        .unwrap();
    let socket = TcpStream::connect("127.0.0.1:1025").unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    let mut input = BufReader::new(socket);
    smtp_reply(&mut input, 220);
    for (command, expected) in [
        ("EHLO smtp.sender-fixture.test\r\n".to_owned(), 250),
        ("MAIL FROM:<sender@sender-fixture.test>\r\n".to_owned(), 250),
        (format!("RCPT TO:<{address}>\r\n"), 250),
        ("DATA\r\n".to_owned(), 354),
    ] {
        input.get_mut().write_all(command.as_bytes()).unwrap();
        smtp_reply(&mut input, expected);
    }
    for line in mime.split_inclusive(|b| *b == b'\n') {
        if line.starts_with(b".") {
            input.get_mut().write_all(b".").unwrap();
        }
        input.get_mut().write_all(line).unwrap();
    }
    input.get_mut().write_all(b"\r\n.\r\n").unwrap();
    smtp_reply(&mut input, 250);
    input.get_mut().write_all(b"QUIT\r\n").unwrap();
    smtp_reply(&mut input, 221);
    mime
}

pub(super) fn sync(f: &Fixture, s: &Server, h: &Path, account: &str, id: &str) {
    let result = operation(f, s, h, id, account, json!({"type":"sync"}));
    assert_eq!(result["data"]["state"], "confirmed", "{result}");
}

pub(super) fn messages(f: &Fixture, s: &Server, h: &Path, account: &str) -> Vec<Value> {
    let result = call(
        f,
        s,
        h,
        "GET",
        &format!("/mail/messages?account_id={account}&limit=100"),
        None,
    );
    assert_eq!(result.status, 200, "{}", result.body);
    result.body["items"].as_array().unwrap().clone()
}

fn active_source(f: &Fixture, s: &Server, h: &Path, account: &str) -> Value {
    messages(f, s, h, account)
        .into_iter()
        .find(|v| {
            v["data"]["subject"] == "Hosted 原件与附件（隔离）"
                && v["data"]["remote_missing"] == false
        })
        .expect("live SMTP source")
}

fn reconnect(f: &Fixture, s: &Server, h: &Path, id: &str, address: &str) {
    let account = object(f, s, h, "accounts", id);
    let result = call(
        f,
        s,
        h,
        "POST",
        "/mail/commands",
        Some(
            &json!({"request_id":format!("disconnect-{id}"),"mail_object_id":id,"base_version":account["version"],"operation":{"type":"disconnect_account"}}),
        ),
    );
    assert_eq!(result.status, 200, "{}", result.body);
    assert_eq!(result.body["mail"]["data"]["status"], "disconnected");
    let result = call(
        f,
        s,
        h,
        "POST",
        &format!("/mail/accounts/{id}/hosted/authorize"),
        Some(&json!({"address":address})),
    );
    assert_eq!(result.status, 200, "{}", result.body);
    assert_eq!(result.body["mail"]["data"]["status"], "ready");
}

fn seed(f: &Fixture, s: &Server, h: &Path, id: &str, address: &str) -> Value {
    provision(f, s, h, id, address);
    incoming(address);
    sync(f, s, h, id, "hosted-initial-sync");
    let source = active_source(f, s, h, id);
    assert_eq!(
        source["data"]["is_read"], false,
        "BODY.PEEK must not mark read"
    );
    assert_eq!(source["data"]["content_complete"], true);
    let hash = source["data"]["attachments"][0]["blob"].as_str().unwrap();
    assert_eq!(bytes(f, hash), ATTACHMENT);
    let mime = bytes(f, source["data"]["mime"]["hash"].as_str().unwrap());
    let parsed = mail_parser::MessageParser::default().parse(&mime).unwrap();
    assert_eq!(
        parsed.message_id(),
        Some("hub-fixture-source@sender-fixture.test")
    );
    assert_eq!(
        parsed.attachments().next().unwrap().decoded().as_ref(),
        ATTACHMENT
    );
    source
}

fn received_message(subject: &str) {
    let directory =
        PathBuf::from(std::env::var("PHUB_TEST_SMTP_STATE").expect("synthetic receiver state"))
            .canonicalize()
            .unwrap();
    assert!(
        directory
            .to_str()
            .unwrap()
            .starts_with("/root/Project/target/mail-hosted/")
    );
    let records = fs::read_to_string(directory.join("delivered.jsonl")).unwrap();
    let mut recipients = std::collections::BTreeSet::new();
    for line in records.lines() {
        let record: Value = serde_json::from_str(line).unwrap();
        let digest = record["sha256"].as_str().unwrap();
        assert_eq!(digest.len(), 64);
        assert!(digest.bytes().all(|b| b.is_ascii_hexdigit()));
        let bytes = fs::read(directory.join(format!("{digest}.eml"))).unwrap();
        let parsed = mail_parser::MessageParser::default().parse(&bytes).unwrap();
        if parsed.subject() != Some(subject) {
            continue;
        }
        assert!(parsed.bcc().is_none(), "Bcc header must not leave Mox");
        assert!(parsed.cc().unwrap().contains("copy@mx-fixture.test"));
        assert!(
            parsed
                .in_reply_to()
                .unwrap()
                .iter()
                .any(|id| id == "hub-fixture-source@sender-fixture.test")
        );
        assert_eq!(
            parsed.attachments().next().unwrap().decoded().as_ref(),
            ATTACHMENT
        );
        for address in record["recipients"].as_array().unwrap() {
            recipients.insert(address.as_str().unwrap().to_owned());
        }
    }
    assert_eq!(
        recipients,
        [
            "ok@mx-fixture.test",
            "copy@mx-fixture.test",
            "private@mx-fixture.test"
        ]
        .into_iter()
        .map(str::to_owned)
        .collect()
    );
}

fn policy(path: &Path, value: &[u8]) {
    let mut temp = NamedTempFile::new_in(path.parent().unwrap()).unwrap();
    temp.write_all(value).unwrap();
    temp.as_file().sync_all().unwrap();
    temp.persist(path).unwrap();
}

struct RestorePolicy {
    path: PathBuf,
    original: Vec<u8>,
}

impl Drop for RestorePolicy {
    fn drop(&mut self) {
        policy(&self.path, &self.original);
    }
}

/// Real per-recipient queue effects. Never resubmits the original Send.
fn partial_delivery(f: &Fixture, s: &Server, h: &Path, account: &str) {
    let directory = PathBuf::from(std::env::var("PHUB_TEST_SMTP_STATE").unwrap())
        .canonicalize()
        .unwrap();
    assert!(
        directory
            .to_str()
            .unwrap()
            .starts_with("/root/Project/target/mail-hosted/")
    );
    let path = directory.join("policy.json");
    let original = fs::read(&path).unwrap();
    let _restore = RestorePolicy {
        path: path.clone(),
        original: original.clone(),
    };
    let mut settings: Value = serde_json::from_slice(&original).unwrap();
    settings["release_deferred"] = json!(false);
    policy(&path, &serde_json::to_vec(&settings).unwrap());
    let subject = format!("Hosted mixed recipients {account}");
    let mut data = draft_data(account, &subject);
    data["to"] = json!([{"name":"Accepted","address":"ok@mx-fixture.test"}]);
    data["cc"] = json!([{"name":"Deferred","address":"defer@mx-fixture.test"}]);
    data["bcc"] = json!([{"name":"Permanent failure","address":"permanent@mx-fixture.test"}]);
    draft(f, s, h, "mixed-draft", data);
    let accepted = operation(
        f,
        s,
        h,
        "mixed-send",
        account,
        json!({"type":"send","draft_id":"mixed-draft","draft_version":1,"retry_of":null,"duplicate_warning_ack":false}),
    );
    assert_eq!(accepted["data"]["state"], "accepted", "{accepted}");
    let ids = accepted["data"]["remote_ids"].as_array().unwrap().clone();
    assert_eq!(ids.len(), 3);
    let deadline = Instant::now() + Duration::from_secs(30);
    for n in 0..100 {
        sync(f, s, h, account, &format!("mixed-pending-{n}"));
        let current = object(f, s, h, "operations", "mixed-send");
        assert_eq!(current["data"]["remote_ids"], json!(ids));
        if current["data"]["phase"] == "smtp_partial_failure" {
            assert_eq!(current["data"]["state"], "accepted");
            break;
        }
        assert!(
            Instant::now() < deadline,
            "not observed partial failure: {current}"
        );
        thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        object(f, s, h, "operations", "mixed-send")["data"]["phase"],
        "smtp_partial_failure"
    );
    assert!(
        messages(f, s, h, account).iter().any(|v| {
            let Some(hash) = v["data"]["mime"]["hash"].as_str() else {
                return false;
            };
            let raw = bytes(f, hash);
            let raw = String::from_utf8_lossy(&raw);
            raw.contains("multipart/report")
                && raw.contains(&subject)
                && raw.contains("permanent@mx-fixture.test")
        }),
        "real permanent-failure DSN must be saved through IMAP"
    );
    settings["release_deferred"] = json!(true);
    policy(&path, &serde_json::to_vec(&settings).unwrap());
    let config = runtime();
    for id in &ids {
        let id = id.as_str().unwrap().strip_prefix("queue:").unwrap();
        let mut command = Command::new(config.parent().unwrap().join("mox"));
        let result = command
            .arg("-config")
            .arg(&config)
            .args(["queue", "retired", "print", id])
            .output()
            .unwrap();
        if !result.status.success() {
            let result = Command::new(config.parent().unwrap().join("mox"))
                .arg("-config")
                .arg(&config)
                .args(["queue", "schedule", "-ids", id, "-now", "0"])
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "schedule same synthetic queue item"
            );
        }
    }
    let deadline = Instant::now() + Duration::from_secs(30);
    for n in 0..100 {
        sync(f, s, h, account, &format!("mixed-complete-{n}"));
        let current = object(f, s, h, "operations", "mixed-send");
        assert_eq!(current["data"]["remote_ids"], json!(ids));
        if current["data"]["phase"] == "smtp_failed" {
            assert_eq!(current["data"]["state"], "failed");
            return;
        }
        assert!(
            Instant::now() < deadline,
            "not observed final partial failure: {current}"
        );
        thread::sleep(Duration::from_millis(100));
    }
    panic!("mixed delivery remained pending");
}

#[test]
#[ignore = "explicit PHUB_TEST_MOX=1 and private normal Mox/SMTP fixture required"]
fn mail_hosted_actual_provision_imap_send_delivery_and_backup() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = MailProvider::start();
    let mut command = f.command();
    configure(&mut command, &peer);
    let mut s = Server::start_command(&f, command);
    let h = browser(&f, &s, &key);
    let (id, address) = identity();
    let source = seed(&f, &s, &h, &id, &address);
    reconnect(&f, &s, &h, &id, &address);
    let attachment = source["data"]["attachments"][0].clone();
    let mime_hash = source["data"]["mime"]["hash"].as_str().unwrap().to_owned();
    let original_mime = bytes(&f, &mime_hash);
    let read = operation(
        &f,
        &s,
        &h,
        "hosted-read",
        &id,
        json!({"type":"set_read","message_id":source["id"],"source_version":source["version"],"is_read":true}),
    );
    assert_eq!(read["data"]["state"], "confirmed", "{read}");
    let source = active_source(&f, &s, &h, &id);
    assert_eq!(source["data"]["is_read"], true);
    assert_eq!(bytes(&f, &mime_hash), original_mime);

    for mode in ["reply", "reply_all", "forward"] {
        let draft_id = format!("hosted-{mode}");
        let subject = format!("Hosted {id} {mode} actual loopback");
        let mut data = draft_data(&id, &subject);
        data["mode"] = json!(mode);
        data["source_message_id"] = source["id"].clone();
        data["to"] = json!([{"name":"Recipient","address":"ok@mx-fixture.test"}]);
        data["cc"] = json!([{"name":"Copy","address":"copy@mx-fixture.test"}]);
        data["bcc"] = json!([{"name":"Private","address":"private@mx-fixture.test"}]);
        data["attachments"] = json!([{"hash":attachment["blob"],"name":"outgoing.bin","content_type":"application/octet-stream","bytes":ATTACHMENT.len()}]);
        draft(&f, &s, &h, &draft_id, data);
        let send_id = format!("send-{draft_id}");
        let sent = operation(
            &f,
            &s,
            &h,
            &send_id,
            &id,
            json!({"type":"send","draft_id":draft_id,"draft_version":1,"retry_of":null,"duplicate_warning_ack":false}),
        );
        assert_eq!(sent["data"]["state"], "accepted", "{sent}");
        assert_eq!(sent["data"]["phase"], "smtp_queued", "{sent}");
        assert_eq!(sent["data"]["remote_ids"].as_array().unwrap().len(), 3);
        let deadline = Instant::now() + Duration::from_secs(30);
        for attempt in 0..100 {
            sync(&f, &s, &h, &id, &format!("observe-{mode}-{attempt}"));
            let observed = object(&f, &s, &h, "operations", &send_id);
            if observed["data"]["state"] == "confirmed" {
                assert_eq!(observed["data"]["phase"], "smtp_delivered");
                break;
            }
            assert!(
                Instant::now() < deadline,
                "SMTP delivery did not complete: {observed}"
            );
            thread::sleep(Duration::from_millis(200));
        }
        assert_eq!(
            object(&f, &s, &h, "operations", &send_id)["data"]["state"],
            "confirmed"
        );
        received_message(&subject);
        let sent_copy = messages(&f, &s, &h, &id)
            .into_iter()
            .find(|v| v["data"]["subject"] == subject)
            .unwrap();
        assert_eq!(
            sent_copy["data"]["bcc"][0]["address"],
            "private@mx-fixture.test"
        );
    }
    let folder = call(
        &f,
        &s,
        &h,
        "GET",
        &format!("/mail/folders?account_id={id}&limit=100"),
        None,
    );
    let archive = folder.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["data"]["display_name"] == "Archive")
        .unwrap();
    let moved = operation(
        &f,
        &s,
        &h,
        "hosted-move",
        &id,
        json!({"type":"move","message_id":source["id"],"source_version":source["version"],"folder_id":archive["id"]}),
    );
    assert_eq!(moved["data"]["state"], "confirmed", "{moved}");
    let old = object(&f, &s, &h, "messages", source["id"].as_str().unwrap());
    assert_eq!(old["data"]["remote_missing"], true);
    let moved_source = active_source(&f, &s, &h, &id);
    assert_ne!(
        moved_source["id"], source["id"],
        "IMAP MOVE uses new folder UID identity"
    );
    assert_eq!(moved_source["data"]["mime"]["hash"], mime_hash);
    let deleted = operation(
        &f,
        &s,
        &h,
        "hosted-trash",
        &id,
        json!({"type":"delete","message_id":moved_source["id"],"source_version":moved_source["version"]}),
    );
    assert_eq!(deleted["data"]["state"], "confirmed", "{deleted}");
    assert_eq!(bytes(&f, &mime_hash), original_mime);
    let current = active_source(&f, &s, &h, &id);
    let trash = folder.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["data"]["display_name"] == "Trash")
        .unwrap();
    assert!(
        current["data"]["folder_ids"]
            .as_array()
            .unwrap()
            .contains(&trash["id"])
    );
    assert!(f.count("SELECT count(*) FROM mail_effect_receipts WHERE json_extract(observation_json,'$.kind')='delivery'")>=3);
    partial_delivery(&f, &s, &h, &id);
    let before = mail_rows(&f);
    let backup = f.directory.path().join("hosted-backup");
    backup_ok(&f, "create", &f.db, Some(&backup));
    backup_ok(&f, "check", &backup, None);
    let restored = restore_fixture(&backup, "hosted-restored");
    assert_eq!(mail_rows(&restored), before);
    assert_eq!(bytes(&restored, &mime_hash), original_mime);
    assert_eq!(
        f.rows("SELECT encrypted_json FROM mail_hosted_provisions ORDER BY account_id"),
        restored.rows("SELECT encrypted_json FROM mail_hosted_provisions ORDER BY account_id")
    );
    s.stop();
    peer.assert_clean();
}

#[test]
#[ignore = "explicit private Mox runtime; manual browser/Android acceptance"]
fn mail_hosted_browser_fixture() {
    let stop = PathBuf::from(std::env::var("PHUB_HOSTED_UI_STOP_FILE").expect("owned stop file"));
    assert!(stop.to_str().unwrap().starts_with("/tmp/personal-hub-"));
    let port: u16 = std::env::var("PHUB_HOSTED_UI_PORT")
        .unwrap_or_else(|_| "3393".into())
        .parse()
        .unwrap();
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = MailProvider::start();
    let mut command = f.command();
    configure(&mut command, &peer);
    command
        .env("PERSONAL_HUB_BIND", format!("127.0.0.1:{port}"))
        .env(
            "PERSONAL_HUB_MAIL_GMAIL_REDIRECT_URI",
            format!("http://127.0.0.1:{port}/mail/oauth/callback"),
        )
        .env(
            "PERSONAL_HUB_MAIL_GRAPH_REDIRECT_URI",
            format!("http://127.0.0.1:{port}/mail/oauth/callback"),
        );
    let mut s = Server::start_command(&f, command);
    let h = browser(&f, &s, &key);
    let (id, address) = identity();
    seed(&f, &s, &h, &id, &address);
    create_account(&f, &s, &h, "native-graph", "graph", "graph");
    let state = super::providers::graph_authorization(&f, &s, &h, &peer, "native-graph");
    super::providers::callback(&f, &s, &state, "complete");
    sync(&f, &s, &h, "native-graph", "hosted-preview-graph-sync");
    create_account(&f, &s, &h, "preview-gmail", "gmail", "gmail");
    super::gmail::connect(&f, &s, &h, &peer, "preview-gmail", false);
    sync(&f, &s, &h, "preview-gmail", "hosted-preview-gmail-sync");
    let mut data = draft_data(&id, "自建邮箱未发送草稿（隔离）");
    data["to"] = json!([{"name":"Loopback recipient","address":"ok@mx-fixture.test"}]);
    draft(&f, &s, &h, "hosted-preview-draft", data);
    println!("HOSTED_UI_URL=http://127.0.0.1:{port}");
    println!(
        "HOSTED_UI_KEY_FILE={}",
        f.header("ui-owner.key", &key).display()
    );
    println!("HOSTED_UI_DIRECTORY={}", f.directory.path().display());
    println!("HOSTED_UI_PROVIDER_ORIGIN={}", peer.origin());
    println!("HOSTED_UI_ACCOUNT={id}");
    println!("HOSTED_UI_ADDRESS={address}");
    println!("HOSTED_UI_READY=1; only synthetic loopback recipients at mx-fixture.test");
    while !stop.exists() {
        thread::sleep(Duration::from_millis(200));
    }
    s.stop();
    peer.assert_clean();
    println!("HOSTED_UI_CLEANED=1");
}
