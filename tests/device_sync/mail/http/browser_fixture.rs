//! Opt-in browser fixture using the normal server and existing local mail peer.
use super::*;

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
    command
        .env("PERSONAL_HUB_BIND", format!("127.0.0.1:{port}"))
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
    let auth = call(
        &f,
        &s,
        &h,
        "POST",
        "/mail/accounts/preview-outlook/oauth/start",
        Some(&json!({})),
    );
    assert_eq!(auth.status, 200, "{}", auth.body);
    let authorize = reqwest::Url::parse(auth.body["authorization_url"].as_str().unwrap()).unwrap();
    assert_eq!(authorize.origin().ascii_serialization(), peer.origin());
    let query: HashMap<_, _> = authorize.query_pairs().into_owned().collect();
    let consent = request(
        &f,
        peer.origin().trim_start_matches("http://"),
        None,
        "GET",
        &format!("{}?{}", authorize.path(), authorize.query().unwrap()),
        None,
    );
    assert_eq!(consent.status, 302);
    let callback = request(
        &f,
        &s.address,
        None,
        "GET",
        &format!(
            "/mail/oauth/callback?state={}&code=isolated-code",
            query["state"]
        ),
        None,
    );
    assert_eq!(callback.status, 303);
    assert!(
        callback
            .headers
            .contains("location: /mail?authorization=complete")
    );
    let synced = operation(
        &f,
        &s,
        &h,
        "preview-mail-sync",
        "preview-outlook",
        json!({"type":"sync"}),
    );
    assert_eq!(synced["data"]["state"], "confirmed", "{synced}");
    let mut message = draft_data("preview-outlook", "下周项目评审的补充说明（模拟草稿）");
    message["body_text"] = json!(
        "你好，\n\n本周的会议记录已整理，待确认事项会在评审前补充。\n\n这是一份隔离 UI 验证草稿，未发送。\n"
    );
    message["cc"] = json!([{"name":"模拟抄送","address":"review@example.test"}]);
    draft(&f, &s, &h, "preview-mail-draft", message);
    create_account(&f, &s, &h, "preview-gmail", "gmail", "gmail");
    gmail::connect(&f, &s, &h, &peer, "preview-gmail", false);
    let gmail_synced = operation(
        &f,
        &s,
        &h,
        "preview-gmail-sync",
        "preview-gmail",
        json!({"type":"sync"}),
    );
    assert_eq!(gmail_synced["data"]["state"], "confirmed", "{gmail_synced}");
    draft(
        &f,
        &s,
        &h,
        "preview-gmail-draft",
        draft_data("preview-gmail", "Gmail 未发送草稿（模拟）"),
    );
    crate::support::ui_browser_seed::seed(&f, &s, &h);
    println!("UI_BROWSER_URL=http://127.0.0.1:{port}");
    println!("UI_BROWSER_DIRECTORY={}", f.directory.path().display());
    let key_file = f.header("ui-owner.key", &key);
    println!("UI_BROWSER_KEY_FILE={}", key_file.display());
    println!("UI_BROWSER_PROVIDER_ORIGIN={}", peer.origin());
    println!(
        "UI_BROWSER_READY=1; Graph and Gmail synthetic messages and Hub drafts; no real mail connection"
    );
    let drop_send_file = stop_file.with_file_name("drop-next-send");
    while !stop_file.exists() {
        if drop_send_file.exists() {
            std::fs::remove_file(&drop_send_file).expect("consume owned test signal");
            peer.drop_next_send();
            println!("UI_BROWSER_DROP_NEXT_SEND_ARMED=1");
        }
        thread::sleep(Duration::from_millis(200));
    }
    peer.assert_clean();
    s.stop();
    drop(s);
    drop(peer);
    drop(f);
    println!("UI_BROWSER_CLEANED=1");
}
