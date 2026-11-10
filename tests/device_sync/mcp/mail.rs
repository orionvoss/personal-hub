use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_mail_formal_drafts_schema_and_explicit_external_intent() {
    let f = Fixture::new();
    let header = f.add("mail-mcp");
    let web = f.add("mail-web");
    let peer = crate::support::mail_provider::MailProvider::start();
    let mut command = f.command();
    peer.configure(&mut command);
    let mut s = Server::start_command(&f, command);
    assert_eq!(call(&f,&s,&web,"POST","/mail/commands",Some(&json!({"request_id":"account","mail_object_id":"graph","base_version":0,"operation":{"type":"create_account","provider":"graph","config_id":"graph","label":"模拟来源"}}))).status,200);
    let config = mcp_config(&f, &s.address, &header, "mail-client", true);
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    let tools = m.service.as_ref().unwrap().list_all_tools().await.unwrap();
    assert_eq!(
        tools.iter().filter(|t| t.name.starts_with("mail_")).count(),
        14
    );
    assert!(!tools.iter().any(|t| matches!(
        t.name.as_ref(),
        "mail_token" | "mail_login" | "mail_authorize"
    )));
    m.baseline().await;
    let accounts = m.ok("mail_accounts", json!({})).await;
    assert_eq!(
        accounts["items"][0]["data"]["status"],
        "authorization_required"
    );
    let draft = json!({"account_id":"graph","mode":"new","source_message_id":null,"to":[{"name":"模拟收件人","address":"recipient@example.test"}],"cc":[],"bcc":[],"subject":"仅保存草稿","body_text":"x".repeat(40_000),"attachments":[],"tags":["模拟"],"links":[]});
    // The normal mail body limit intentionally exceeds the original 32 KiB MCP envelope.
    let created = m
        .ok(
            "mail_draft_create",
            json!({"request_id":"draft","id":"draft","base_version":0,"data":draft}),
        )
        .await;
    assert_eq!(created["mail"]["data"], draft);
    assert_eq!(
        m.ok("mail_get", json!({"id":"draft"})).await["mail"],
        created["mail"]
    );
    assert_eq!(
        m.ok("mail_drafts", json!({"account_id":"graph"})).await["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let mut remote = draft.clone();
    remote["subject"] = json!("网页修改");
    assert_eq!(call(&f,&s,&web,"POST","/mail/commands",Some(&json!({"request_id":"web-update","mail_object_id":"draft","base_version":1,"operation":{"type":"replace_draft","data":remote}}))).status,200);
    let mut local = draft.clone();
    local["subject"] = json!("本地候选");
    assert_eq!(
        m.call(
            "mail_draft_update",
            json!({"request_id":"stale","id":"draft","base_version":1,"data":local})
        )
        .await["error"],
        "version_conflict"
    );
    let conflicts = m.ok("conflict_list", json!({})).await;
    let id = conflicts["conflicts"][0]["id"].clone();
    let review = m.ok("conflict_get", json!({"id":id})).await;
    assert_eq!(review["conflict"]["base"]["data"]["subject"], "仅保存草稿");
    assert_eq!(review["conflict"]["local"]["data"]["subject"], "本地候选");
    m.ok("conflict_decide",json!({"request_id":"manual","id":id,"expected_version":2,"choice":"use_local","confirm":true})).await;
    m.ok(
        "conflict_apply",
        json!({"request_id":"apply","id":id,"decision_id":"manual","confirm":true}),
    )
    .await;
    assert_eq!(
        m.ok("mail_get", json!({"id":"draft"})).await["mail"]["version"],
        3
    );
    let queue = json!({"request_id":"unsolicited","id":"outbox","base_version":0,"account_id":"graph","action":{"type":"send","draft_id":"draft","draft_version":3,"retry_of":null,"duplicate_warning_ack":false}});
    assert_eq!(
        m.call("mail_queue", queue).await["error"],
        "invalid_arguments"
    );
    assert_eq!(
        f.count("SELECT count(*) FROM mail_objects WHERE kind='operation'"),
        0
    );
    m.close().await;
    s.stop();
}
