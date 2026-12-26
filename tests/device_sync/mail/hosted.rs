//! Opt-in integration with the isolated normal Mox process and loopback SMTP peer.
//! No credentials or runtime paths from an ordinary development shell are reused.
use super::*;
use crate::support::mail_provider::{MailProvider, fixture_mime};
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

fn start_provision(f: &Fixture, s: &Server, h: &Path, id: &str, address: &str) -> (String, Value) {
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
    (
        format!("/mail/accounts/{id}/hosted/provision"),
        json!({"request_id":format!("provision-{id}"),"base_version":1,"address":address}),
    )
}

fn finish_provision(f: &Fixture, s: &Server, h: &Path, route: &str, body: Value) -> Value {
    let created = call(f, s, h, "POST", route, Some(&body));
    assert_eq!(created.status, 200, "{}", created.body);
    assert_eq!(created.body["mail"]["data"]["status"], "ready");
    let repeat = call(f, s, h, "POST", route, Some(&body));
    assert_eq!(repeat.status, 200, "{}", repeat.body);
    assert_eq!(
        repeat.bytes, created.bytes,
        "same frozen provision replays its original receipt"
    );
    let mut changed = body;
    changed["address"] = json!("different@mailbox-fixture.test");
    assert_eq!(call(f, s, h, "POST", route, Some(&changed)).status, 409);
    created.body["mail"].clone()
}

pub(super) fn provision(f: &Fixture, s: &Server, h: &Path, id: &str, address: &str) -> Value {
    let (route, body) = start_provision(f, s, h, id, address);
    finish_provision(f, s, h, &route, body)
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
    let mime = fixture_mime(
        address,
        "Hosted 原件与附件（隔离）",
        "hub-fixture-source@sender-fixture.test",
        "实际 SMTP 接收的正文。\nThis is a synthetic MIME source.",
        &[("hosted-source.bin", ATTACHMENT)],
    );
    receive_mime(address, &mime);
    mime
}

pub(super) fn receive_mime(address: &str, mime: &[u8]) {
    let socket = TcpStream::connect("127.0.0.1:1025").unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    let mut input = BufReader::new(socket);
    smtp_reply(&mut input, 220);
    for (command, expected) in [
        ("EHLO [127.0.0.1]\r\n".to_owned(), 250),
        // An empty envelope sender exercises real inbound SMTP on the private
        // network without relying on public MX lookup for a synthetic domain.
        ("MAIL FROM:<>\r\n".to_owned(), 250),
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
}

pub(super) fn sync(f: &Fixture, s: &Server, h: &Path, account: &str, id: &str) {
    let result = operation(f, s, h, id, account);
    assert_eq!(result["state"], "complete", "{result}");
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

fn receive_source(f: &Fixture, s: &Server, h: &Path, id: &str, address: &str) -> Value {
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

#[test]
#[ignore = "explicit PHUB_TEST_MOX=1 and private normal Mox/SMTP fixture required"]
fn mail_hosted_actual_provision_receive_reconnect_and_backup() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = MailProvider::start();
    let mut command = f.command();
    configure(&mut command, &peer);
    let mut s = Server::start_command(&f, command);
    let h = browser(&f, &s, &key);
    let (id, address) = identity();
    let (route, body) = start_provision(&f, &s, &h, &id, &address);
    f.connection()
        .execute_batch(
            "CREATE TRIGGER test_interrupt_provision BEFORE UPDATE ON mail_hosted_provisions
             WHEN NEW.status = 'complete' BEGIN SELECT RAISE(ABORT, 'fixture interruption'); END;",
        )
        .unwrap();
    assert_eq!(call(&f, &s, &h, "POST", &route, Some(&body)).status, 500);
    assert_eq!(
        f.count("SELECT count(*) FROM mail_hosted_provisions WHERE status='pending'"),
        1
    );
    s.stop();
    f.connection()
        .execute_batch("DROP TRIGGER test_interrupt_provision;")
        .unwrap();
    let mut command = f.command();
    configure(&mut command, &peer);
    let mut s = Server::start_command(&f, command);
    finish_provision(&f, &s, &h, &route, body);
    let source = receive_source(&f, &s, &h, &id, &address);
    reconnect(&f, &s, &h, &id, &address);
    let attachment = source["data"]["attachments"][0].clone();
    let mime_hash = source["data"]["mime"]["hash"].as_str().unwrap().to_owned();
    let original_mime = bytes(&f, &mime_hash);
    let read = call(
        &f,
        &s,
        &h,
        "POST",
        "/mail/commands",
        Some(
            &json!({"request_id":"hosted-local-read","mail_object_id":source["id"],"base_version":source["version"],
            "operation":{"type":"set_local_read","read":true}}),
        ),
    );
    assert_eq!(read.status, 200, "{}", read.body);
    assert_eq!(read.body["mail"]["data"]["is_read"], false);
    assert_eq!(read.body["mail"]["data"]["local"]["read"], true);
    let source = read.body["mail"].clone();
    let local = json!({"read":true,"tags":["收件"],"archived":true,"links":[]});
    annotate(&f, &s, &h, &source, local.clone());
    sync(&f, &s, &h, &id, "hosted-after-reconnect");
    let received = active_source(&f, &s, &h, &id);
    assert_eq!(received["data"]["is_read"], false);
    assert_eq!(received["data"]["local"], local);
    assert_eq!(received["data"]["mime"]["hash"], mime_hash);
    assert_eq!(messages(&f, &s, &h, &id).len(), 1);
    assert_eq!(
        call(
            &f,
            &s,
            &h,
            "GET",
            &format!("/mail/blobs/{}", attachment["blob"].as_str().unwrap()),
            None
        )
        .bytes,
        ATTACHMENT
    );
    s.stop();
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
    peer.assert_clean();
}

#[test]
#[ignore = "explicit private Mox runtime; manual browser acceptance"]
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
    provision(&f, &s, &h, &id, &address);
    receive_source(&f, &s, &h, &id, &address);
    create_account(&f, &s, &h, "native-graph", "graph", "graph");
    let state = super::providers::graph_authorization(&f, &s, &h, &peer, "native-graph");
    super::providers::callback(&f, &s, &state, "complete");
    sync(&f, &s, &h, "native-graph", "hosted-preview-graph-sync");
    create_account(&f, &s, &h, "preview-gmail", "gmail", "gmail");
    super::gmail::connect(&f, &s, &h, &peer, "preview-gmail");
    sync(&f, &s, &h, "preview-gmail", "hosted-preview-gmail-sync");
    println!("HOSTED_UI_URL=http://127.0.0.1:{port}");
    println!(
        "HOSTED_UI_KEY_FILE={}",
        f.header("ui-owner.key", &key).display()
    );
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
    println!("HOSTED_UI_INVITE_FILE={}", link.display());
    println!("HOSTED_UI_DIRECTORY={}", f.directory.path().display());
    println!("HOSTED_UI_PROVIDER_ORIGIN={}", peer.origin());
    println!("HOSTED_UI_ACCOUNT={id}");
    println!("HOSTED_UI_ADDRESS={address}");
    println!("HOSTED_UI_READY=1; synthetic messages from isolated loopback providers");
    while !stop.exists() {
        thread::sleep(Duration::from_millis(200));
    }
    s.stop();
    peer.assert_clean();
    println!("HOSTED_UI_CLEANED=1");
}
