use super::*;
use crate::support::random_hex;

const PATH: &str = "/mail/inbound/cloudflare";
const MIME: &str = concat!(
    "From: Person <header@example.test>\r\nTo: hidden@example.test\r\n",
    "Message-ID: <same@example.test>\r\nSubject: 中文通知\r\nMIME-Version: 1.0\r\n",
    "Content-Type: multipart/mixed; boundary=test\r\n\r\n",
    "--test\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>你好 12345</p>\r\n",
    "--test\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=test.bin\r\n",
    "Content-Transfer-Encoding: base64\r\n\r\nAP8B\r\n--test--\r\n"
);

fn configured(f: &Fixture, token: &str) -> Server {
    let mut cmd = f.command();
    cmd.env(
        "PERSONAL_HUB_MAIL_INBOUND_DOMAINS",
        "Example.test,other.test",
    )
    .env("PERSONAL_HUB_MAIL_INBOUND_TOKEN", token);
    Server::start_command(f, cmd)
}

fn change(f: &Fixture, s: &Server, h: &Path, id: &str, version: u32, op: Value) -> Response {
    call(
        f,
        s,
        h,
        "POST",
        "/mail/commands",
        Some(
            &json!({"request_id":random_hex(),"mail_object_id":id,"base_version":version,"operation":op}),
        ),
    )
}

async fn post(s: &Server, token: &str, to: &str, id: u32, time: i64, mime: &str) -> (u16, Value) {
    let meta = json!({"id":format!("{id:032x}"),"from":"bounce@example.test","to":to,"size":mime.len(),"received_ms":time});
    let response = reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .post(format!("http://{}{PATH}", s.address))
        .bearer_auth(token)
        .header("Content-Type", "message/rfc822")
        .header(
            "X-Mail-Envelope",
            percent_encoding::utf8_percent_encode(
                &meta.to_string(),
                percent_encoding::NON_ALPHANUMERIC,
            )
            .to_string(),
        )
        .body(mime.to_owned())
        .send()
        .await
        .unwrap();
    (
        response.status().as_u16(),
        response.json().await.unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn mail_inbound_chinese_charsets() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let token = random_hex();
    let s = configured(&f, &token);
    let h = browser(&f, &s, &key);
    let to = "inbox@example.test";
    let create = json!({"type":"create_mailbox","address":to,"label":"收件"});
    assert_eq!(change(&f, &s, &h, "a", 0, create).status, 200);
    let time = f.count("SELECT CAST(unixepoch('subsec')*1000 AS INTEGER)");

    // RFC 2047 headers and quoted-printable bodies, including GBK extensions
    // and a four-byte GB18030 character.
    for (n, charset, encoded, expected) in [
        (1, "UTF-8", "=E4=B8=AD=E6=96=87", "中文"),
        (2, "GB2312", "=D6=D0=CE=C4", "中文"),
        (3, "GBK", "=D6=D0=CE=C4=FD=93", "中文龘"),
        (4, "GB18030", "=D6=D0=CE=C4=95=32=82=36", "中文𠀀"),
        (5, "Big5", "=A4=A4=A4=E5", "中文"),
    ] {
        let mime = format!(
            "From: =?{charset}?Q?{encoded}?= <sender@example.test>\r\n\
             To: {to}\r\nSubject: =?{charset}?Q?{encoded}?=\r\n\
             MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=mix\r\n\r\n\
             --mix\r\nContent-Type: multipart/alternative; boundary=alt\r\n\r\n\
             --alt\r\nContent-Type: text/plain; charset={charset}\r\n\
             Content-Transfer-Encoding: quoted-printable\r\n\r\n{encoded}\r\n\
             --alt\r\nContent-Type: text/html; charset={charset}\r\n\
             Content-Transfer-Encoding: quoted-printable\r\n\r\n<p>{encoded}</p>\r\n\
             --alt--\r\n--mix\r\nContent-Type: application/octet-stream\r\n\
             Content-Disposition: attachment; filename=\"=?{charset}?Q?{encoded}.bin?=\"\r\n\
             Content-Transfer-Encoding: base64\r\n\r\nAP8B\r\n--mix--\r\n"
        );
        let (_, ack) = post(&s, &token, to, n, time, &mime).await;
        assert_eq!(ack["status"], "stored", "{charset}: {ack}");
        let id = source_object(&f, "a", &format!("cf:{n:032x}:{to}"));
        let data = &object(&f, &s, &h, "messages", &id)["data"];
        assert_eq!(data["subject"], expected, "{charset}");
        assert_eq!(data["from"]["name"], expected, "{charset}");
        assert_eq!(
            data["attachments"][0]["name"],
            format!("{expected}.bin"),
            "{charset}"
        );
        let url = format!("/mail/messages/{id}/content");
        let body = &call(&f, &s, &h, "GET", &url, None).body["content"];
        assert_eq!(body["text"], expected, "{charset}");
        assert_eq!(body["html"], format!("<p>{expected}</p>"), "{charset}");
    }
}

#[tokio::test]
async fn mail_inbound_delivery_replay_routes_and_restore() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let token = random_hex();
    let mut off = Server::start(&f);
    assert_eq!(
        post(&off, &token, "a@example.test", 1, 1, MIME).await.0,
        404
    );
    off.stop();
    let mut s = configured(&f, &token);
    let h = browser(&f, &s, &key);
    let config = call(&f, &s, &h, "GET", "/mail/config", None).body;
    assert_eq!(
        config["inbound_domains"],
        json!(["example.test", "other.test"])
    );
    assert!(!config.to_string().contains(&token));
    let worker = f.header("worker", &format!("Authorization: Bearer {token}"));
    assert_ne!(
        request(&f, &s.address, Some(&worker), "GET", "/mail/messages", None).status,
        200
    );
    assert_eq!(call(&f, &s, &h, "POST", PATH, None).status, 401);
    assert_eq!(post(&s, &key, "a@example.test", 1, 1, MIME).await.0, 401);
    let create = |address: &str| json!({"type":"create_mailbox","address":address,"label":"通知"});
    let to = "a@example.test";
    assert_eq!(
        change(&f, &s, &h, "a", 0, create("A@Example.TEST")).body["mail"]["data"]["address"],
        to
    );
    assert_eq!(change(&f, &s, &h, "a2", 0, create(to)).status, 409);
    assert_eq!(
        change(&f, &s, &h, "bad", 0, create("a@outside.test")).status,
        400
    );
    assert_eq!(
        change(&f, &s, &h, "b", 0, create("b@other.test")).status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &h,
            "POST",
            "/mail/accounts/a/sync",
            Some(&json!({"request_id":"pull","confirm":true}))
        )
        .status,
        409
    );
    let time = f.count("SELECT CAST(unixepoch('subsec')*1000 AS INTEGER)");
    for address in ["unknown@example.test", "a@outside.test"] {
        assert_eq!(post(&s, &token, address, 1, time, MIME).await.0, 422);
    }
    assert_eq!(post(&s, &token, to, 1, 1, MIME).await.0, 422);
    assert_eq!(f.count("SELECT count(*) FROM mail_objects"), 2);
    // Fail after the blob and object writes. No acknowledgement or partial delivery may survive.
    f.connection().execute_batch("CREATE TRIGGER fail_delivery BEFORE INSERT ON mail_effect_receipts BEGIN SELECT RAISE(ABORT,'temporary'); END;").unwrap();
    let failed = post(&s, &token, to, 1, time, MIME).await.0;
    assert!((500..600).contains(&failed));
    f.connection()
        .execute_batch("DROP TRIGGER fail_delivery")
        .unwrap();
    assert_eq!(f.count("SELECT count(*) FROM mail_blobs"), 0);
    assert_eq!(f.count("SELECT count(*) FROM mail_objects"), 2);
    let (status, ack) = post(&s, &token, to, 1, time, MIME).await;
    assert_eq!(status, 200, "{ack}");
    assert_eq!(ack["status"], "stored");
    let id = source_object(&f, "a", &format!("cf:{:032x}:{to}", 1));
    let snapshot = object(&f, &s, &h, "messages", &id);
    let d = &snapshot["data"];
    assert_eq!(d["subject"], "中文通知");
    assert_eq!(d["to"][0]["address"], "hidden@example.test");
    assert_eq!(
        bytes(&f, d["mime"]["hash"].as_str().unwrap()),
        MIME.as_bytes()
    );
    let body = call(
        &f,
        &s,
        &h,
        "GET",
        &format!("/mail/messages/{id}/content"),
        None,
    );
    assert!(
        body.body["content"]["html"]
            .as_str()
            .unwrap()
            .contains("你好")
    );
    let url = format!(
        "/mail/blobs/{}",
        d["attachments"][0]["blob"].as_str().unwrap()
    );
    assert_eq!(call(&f, &s, &h, "GET", &url, None).bytes, [0, 255, 1]);
    assert_ne!(
        request(&f, &s.address, Some(&worker), "GET", &url, None).status,
        200
    );
    annotate(
        &f,
        &s,
        &h,
        &snapshot,
        json!({"read":true,"tags":["已核对"],"archived":true,"links":[]}),
    );
    let before = mail_rows(&f);
    assert_eq!(
        post(&s, &token, to, 1, time, MIME).await.1["status"],
        "duplicate"
    );
    assert_eq!(
        post(&s, &token, to, 1, time, "Subject: changed\r\n\r\nbody")
            .await
            .0,
        409
    );
    assert_eq!(mail_rows(&f), before);
    assert_eq!(post(&s, &token, "b@other.test", 1, time, MIME).await.0, 200);
    assert_eq!(post(&s, &token, to, 2, time, MIME).await.0, 200);
    assert_eq!(
        f.count("SELECT count(*) FROM mail_objects WHERE kind='message'"),
        3
    );
    assert_eq!(f.count("SELECT count(*) FROM mail_parts"), 1);
    assert_eq!(
        post(&s, &token, to, 3, time, "Subject: text\r\n\r\nplain text")
            .await
            .1["status"],
        "stored"
    );
    assert_eq!(
        post(&s, &token, to, 4, time, "broken").await.1["status"],
        "stored_incomplete"
    );
    assert_eq!(
        change(
            &f,
            &s,
            &h,
            "a",
            1,
            json!({"type":"update_account","label":"停用","enabled":false})
        )
        .status,
        200
    );
    assert_eq!(post(&s, &token, to, 5, time, MIME).await.0, 422);
    assert_eq!(
        change(&f, &s, &h, "a", 2, json!({"type":"disconnect_account"})).status,
        200
    );
    assert_eq!(post(&s, &token, to, 6, time, MIME).await.0, 422);
    assert_eq!(change(&f, &s, &h, "a-new", 0, create(to)).status, 200);
    assert_eq!(post(&s, &token, to, 7, time, MIME).await.0, 422);
    assert_eq!(
        object(&f, &s, &h, "messages", &id)["data"]["local"]["archived"],
        true
    );
    s.stop();
    let log = fs::read_to_string(&s.log).unwrap();
    for secret in [token.as_str(), "你好 12345", "bounce@example.test"] {
        assert!(!log.contains(secret));
    }
    let artifact = f.directory.path().join("inbound");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    let restored = restore_fixture(&artifact, "inbound-restored");
    let before = mail_rows(&restored);
    assert_eq!(before, mail_rows(&f));
    let mut retry = configured(&restored, &token);
    assert_eq!(
        post(&retry, &token, to, 1, time, MIME).await.1["status"],
        "duplicate"
    );
    assert_eq!(mail_rows(&restored), before);
    retry.stop();
}
