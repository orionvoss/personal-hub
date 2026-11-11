//! Real API/MCP pagination uses the same complete, chronological query.
use super::*;
use std::collections::HashSet;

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
    let auth = call(
        &f,
        &s,
        &h,
        "POST",
        "/mail/accounts/outlook/oauth/start",
        Some(&json!({})),
    );
    assert_eq!(auth.status, 200);
    let authorize = reqwest::Url::parse(auth.body["authorization_url"].as_str().unwrap()).unwrap();
    assert_eq!(authorize.origin().ascii_serialization(), peer.origin());
    let query: HashMap<_, _> = authorize.query_pairs().into_owned().collect();
    assert_eq!(
        request(
            &f,
            peer.origin().trim_start_matches("http://"),
            None,
            "GET",
            &format!("{}?{}", authorize.path(), authorize.query().unwrap()),
            None
        )
        .status,
        302
    );
    assert_eq!(
        request(
            &f,
            &s.address,
            None,
            "GET",
            &format!(
                "/mail/oauth/callback?state={}&code=isolated-code",
                query["state"]
            ),
            None
        )
        .status,
        303
    );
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
