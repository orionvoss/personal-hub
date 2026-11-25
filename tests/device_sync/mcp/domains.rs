use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};

fn data(title: &str, content: &str) -> Value {
    json!({"title":title,"collection":"References","tags":["fixture"],"links":[],
        "content":content,"url":null,"file":null})
}

fn web_change(f: &Fixture, s: &Server, h: &Path, key: &str, base: i64, operation: Value) -> Value {
    let response = call(
        f,
        s,
        h,
        "POST",
        "/materials/commands",
        Some(
            &json!({"request_id":key,"material_id":"note","base_version":base,"operation":operation}),
        ),
    );
    assert_eq!(
        response.status, 200,
        "material web change was rejected: {}",
        response.body["error"]
    );
    response.body["material"].clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_material_large_note_bookmark_schema_and_manual_candidates() {
    let f = Fixture::new();
    let header = f.add("material-mcp");
    let web = f.add("material-web");
    let mut s = Server::start(&f);
    let config = mcp_config(&f, &s.address, &header, "materials", true);
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    let tools = m.service.as_ref().unwrap().list_all_tools().await.unwrap();
    assert_eq!(
        tools
            .iter()
            .filter(|t| t.name.starts_with("material_"))
            .count(),
        5
    );
    assert!(
        !tools
            .iter()
            .any(|t| matches!(t.name.as_ref(), "material_upload" | "material_read_file"))
    );
    m.baseline().await;

    // A valid 64 KiB note with sixfold JSON escaping exceeds the old 256 KiB
    // frozen-command limit, including when wrapped inside a conflict decision.
    let content = format!("zircon{}", "\u{1}".repeat(65_536 - 6));
    let note = data("Large private-body-marker note", &content);
    let create =
        json!({"request_id":"note-create","id":"note","base_version":0,"kind":"note","data":note});
    let created = m.ok("material_create", create.clone()).await;
    assert!(
        created["material"]["data"] == note,
        "large note content changed on creation"
    );
    assert!(
        m.ok("material_create", create).await == created,
        "idempotent create did not replay its exact original receipt"
    );
    assert!(
        m.ok("material_get", json!({"id":"note"})).await["material"] == created["material"],
        "large note read differs from its created snapshot"
    );
    let found = m
        .ok(
            "material_list",
            json!({"kind":"note","collection":"References","tag":"fixture","q":"zircon","limit":1}),
        )
        .await;
    assert_eq!(found["items"][0]["id"], "note");
    assert_eq!(found["has_more"], false);

    let mut bookmark = data("Saved reference", "Synthetic bookmark notes");
    bookmark["url"] = json!("https://example.invalid/reference");
    let saved = m.ok("material_create", json!({"request_id":"bookmark-create","id":"bookmark","base_version":0,"kind":"bookmark","data":bookmark})).await;
    assert_eq!(saved["material"]["kind"], "bookmark");
    bookmark["url"] = json!("https://example.invalid/revised");
    let updated = m.ok("material_update", json!({"request_id":"bookmark-update","id":"bookmark","base_version":1,"data":bookmark})).await;
    assert_eq!(updated["material"]["version"], 2);
    assert_eq!(
        m.ok("material_get", json!({"id":"bookmark"})).await["material"]["data"],
        bookmark
    );

    let mut remote = note.clone();
    remote["title"] = json!("Other terminal candidate");
    web_change(
        &f,
        &s,
        &web,
        "note-web",
        1,
        json!({"type":"replace","data":remote}),
    );
    let mut local = note;
    local["title"] = json!("Explicit owner-selected candidate");
    let conflict = m
        .call(
            "material_update",
            json!({"request_id":"note-stale","id":"note","base_version":1,"data":local}),
        )
        .await;
    assert_eq!(conflict["error"], "version_conflict");
    assert_eq!(conflict["data"]["reread_tool"], "material_get");
    let candidates = m.ok("conflict_list", json!({})).await;
    let id = candidates["conflicts"][0]["id"].clone();
    let reviewed = m.ok("conflict_get", json!({"id":id})).await;
    assert!(
        reviewed["conflict"]["base"]["data"]["content"] == content,
        "conflict common-base content changed"
    );
    assert!(
        reviewed["conflict"]["local"]["data"] == local,
        "conflict lost the full local candidate"
    );
    m.ok("conflict_decide", json!({"request_id":"choose-local","id":id,"expected_version":2,"choice":"use_local","confirm":true})).await;
    m.ok(
        "conflict_apply",
        json!({"request_id":"apply-local","id":id,"decision_id":"choose-local","confirm":true}),
    )
    .await;
    let chosen = m.ok("material_get", json!({"id":"note"})).await;
    assert_eq!(chosen["material"]["version"], 3);
    assert!(
        chosen["material"]["data"] == local,
        "manual submit changed the selected candidate"
    );

    web_change(&f, &s, &web, "note-web-delete", 3, json!({"type":"delete"}));
    local["title"] = json!("Explicit new identity after deletion");
    assert_eq!(
        m.call(
            "material_update",
            json!({"request_id":"note-after-delete","id":"note","base_version":3,"data":local})
        )
        .await["error"],
        "material_deleted"
    );
    let candidates = m.ok("conflict_list", json!({})).await;
    assert_eq!(candidates["conflicts"].as_array().unwrap().len(), 1);
    let id = candidates["conflicts"][0]["id"].clone();
    m.ok("conflict_decide", json!({"request_id":"recreate-local","id":id,"expected_version":4,"choice":"recreate_local","new_id":"note-copy","confirm":true})).await;
    m.ok("conflict_apply", json!({"request_id":"apply-recreate","id":id,"decision_id":"recreate-local","confirm":true})).await;
    let copied = m.ok("material_get", json!({"id":"note-copy"})).await;
    assert_eq!(copied["material"]["version"], 1);
    assert_eq!(copied["material"]["kind"], "note");
    assert!(
        copied["material"]["data"] == local,
        "recreation lost the full selected candidate"
    );
    assert_eq!(
        m.ok("material_get", json!({"id":"note"})).await["material"]["deleted"],
        true
    );

    assert_eq!(
        m.call(
            "material_delete",
            json!({"request_id":"no-intent","id":"bookmark","base_version":2})
        )
        .await["error"],
        "invalid_arguments"
    );
    let deleted = m
        .ok(
            "material_delete",
            json!({"request_id":"bookmark-delete","id":"bookmark","base_version":2,"confirm":true}),
        )
        .await;
    assert_eq!(deleted["material"]["deleted"], true);
    assert_eq!(deleted["material"]["data"], Value::Null);
    m.baseline().await;
    m.close().await;
    // Restart uses the same validated metadata/body baseline and original receipts.
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    let after_restart = m.ok("material_get", json!({"id":"note-copy"})).await;
    assert!(
        after_restart["material"] == copied["material"],
        "restart changed the recreated note snapshot"
    );
    // GET samples the current global watermark; deleting another object advanced
    // it after the earlier read, without changing this note's own version/data.
    assert_eq!(after_restart["sequence"], deleted["sequence"]);
    assert!(after_restart["sequence"].as_i64().unwrap() > copied["sequence"].as_i64().unwrap());
    assert_eq!(
        m.ok("material_list", json!({})).await["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    m.close().await;
    f.assert_no_credentials_in_logs(&m.log, &[&header, &web]);
    assert!(
        !fs::read_to_string(&m.log)
            .unwrap()
            .contains("private-body-marker")
    );
    s.stop();
}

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

fn header_data() -> Value {
    json!({"format":1,"vault_id":"mcp-vault","key_id":"mcp-key",
        "kdf":{"name":"PBKDF2","hash":"SHA-256","iterations":600000,"salt":STANDARD.encode([21u8;16])},
        "wrap":{"iv":STANDARD.encode([22u8;12]),"ciphertext":STANDARD.encode([23u8;48])}})
}

fn item_data(revision: &str, byte: u8) -> Value {
    json!({"format":1,"vault_id":"mcp-vault","key_id":"mcp-key","revision_id":revision,
        "iv":STANDARD.encode([byte;12]),"ciphertext":STANDARD.encode([byte;32])})
}

fn metadata_only(value: &Value) {
    let text = value.to_string();
    for prohibited in ["ciphertext", "revision_id", "PBKDF2", "wrap", "mcp-key"] {
        assert!(
            !text.contains(prohibited),
            "vault body escaped through MCP: {prohibited}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_vault_metadata_only_and_generic_decisions_cannot_operate_on_secrets() {
    let f = Fixture::new();
    let header = f.add("vault-mcp");
    let web = f.add("vault-web");
    let mut server = Server::start(&f);
    assert_eq!(
        call(
            &f,
            &server,
            &web,
            "POST",
            "/vault/header",
            Some(&json!({"request_id":"initialize","base_version":0,"data":header_data()}))
        )
        .status,
        200
    );
    let initial = item_data("initial", 24);
    assert_eq!(
        call(
            &f,
            &server,
            &web,
            "POST",
            "/vault/items",
            Some(&json!({"request_id":"entry","id":"entry","base_version":0,"data":initial}))
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &f,
            &server,
            &web,
            "PUT",
            "/vault/items/entry",
            Some(&json!({"request_id":"remote","base_version":1,"data":item_data("remote",25)}))
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &f,
            &server,
            &header,
            "PUT",
            "/vault/items/entry",
            Some(&json!({"request_id":"stale","base_version":1,"data":item_data("local",26)}))
        )
        .body["error"],
        "version_conflict"
    );
    let config = mcp_config(&f, &server.address, &header, "vault-metadata", true);
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    // Mcp::call validates every structured result against its discovered outputSchema.
    let tools = m.service.as_ref().unwrap().list_all_tools().await.unwrap();
    assert_eq!(
        tools
            .iter()
            .filter(|t| t.name.starts_with("vault_"))
            .map(|t| t.name.as_ref())
            .collect::<Vec<_>>(),
        vec!["vault_status"]
    );
    assert!(!tools.iter().any(|t| matches!(
        t.name.as_ref(),
        "execute" | "http" | "sql" | "vault_unlock" | "vault_get" | "vault_search"
    )));
    let baseline = m.ok("baseline_sync", json!({"page_size":1})).await;
    assert_eq!(baseline["complete"], true);
    assert_eq!(baseline["snapshot_count"], 2);
    metadata_only(&baseline);
    let status = m.ok("vault_status", json!({})).await;
    assert_eq!(status["initialized"], true);
    assert_eq!(status["item_count"], 1);
    assert_eq!(status["unresolved_conflict_count"], 1);
    assert_eq!(status["lock_state"], "unknown");
    metadata_only(&status);
    let list = m.ok("conflict_list", json!({})).await;
    metadata_only(&list);
    let id = list["conflicts"][0]["id"].clone();
    let details = m.ok("conflict_get", json!({"id":id})).await;
    assert_eq!(details["conflict"]["browser_required"], true);
    assert_eq!(details["conflict"]["current"]["version"], 2);
    assert_eq!(details["conflict"]["command"], json!({}));
    metadata_only(&details);
    let denied=m.call("conflict_decide",json!({"request_id":"generic-keep","id":id,"expected_version":2,"choice":"keep_remote","confirm":true})).await;
    assert_eq!(denied["error"], "vault_browser_required");
    metadata_only(&denied);
    assert_eq!(f.count("SELECT count(*) FROM sync_decisions"), 0);
    let id = id.as_str().unwrap();
    assert_eq!(call(&f,&server,&header,"POST",&format!("/vault/conflicts/{id}/decision"),Some(&json!({"decision_id":"browser-keep","expected_version":2,"action":"keep_remote","confirm":true}))).status,200);
    let denied=m.call("conflict_apply",json!({"request_id":"generic-apply","id":id,"decision_id":"browser-keep","confirm":true})).await;
    assert_eq!(denied["error"], "vault_browser_required");
    metadata_only(&denied);
    assert_eq!(
        f.count("SELECT count(*) FROM sync_decisions WHERE result_status IS NULL"),
        1
    );
    assert_eq!(
        f.count("SELECT count(*) FROM sync_conflicts WHERE resolved=0"),
        1
    );
    assert_eq!(
        call(
            &f,
            &server,
            &header,
            "POST",
            &format!("/vault/conflicts/{id}/apply"),
            Some(&json!({"decision_id":"browser-keep"}))
        )
        .status,
        200
    );
    let resolved = m.ok("conflict_get", json!({"id":id})).await;
    assert_eq!(resolved["conflict"]["resolved"], true);
    metadata_only(&resolved);
    m.close().await;
    let state_path = f.directory.path().join("vault-metadata-state/state.json");
    let state_text = fs::read_to_string(&state_path).unwrap();
    let state: Value = serde_json::from_str(&state_text).unwrap();
    let before_cursor = state["cursor"].as_i64().unwrap();
    assert_eq!(state["snapshots"]["vault:entry"]["version"], 2);
    assert_eq!(state["snapshots"]["vault:entry"]["metadata_format"], 1);
    for prohibited in ["\"ciphertext\"", "\"wrap\"", "\"kdf\"", "\"revision_id\""] {
        assert!(
            !state_text.contains(prohibited),
            "vault cipher field persisted in MCP cache: {prohibited}"
        );
    }
    assert_eq!(call(&f,&server,&web,"PUT","/vault/items/entry",Some(&json!({"request_id":"while-closed","base_version":2,"data":item_data("restart",27)}))).status,200);
    let mut restarted = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    let continued = restarted.ok("baseline_sync", json!({"page_size":1})).await;
    assert_eq!(continued["complete"], true);
    assert_eq!(continued["applied"], 1);
    assert!(continued["cursor"].as_i64().unwrap() > before_cursor);
    metadata_only(&continued);
    restarted.close().await;
    let state_text = fs::read_to_string(&state_path).unwrap();
    let state: Value = serde_json::from_str(&state_text).unwrap();
    assert_eq!(state["snapshots"]["vault:entry"]["version"], 3);
    for prohibited in ["\"ciphertext\"", "\"wrap\"", "\"kdf\"", "\"revision_id\""] {
        assert!(!state_text.contains(prohibited));
    }
    f.assert_no_credentials_in_logs(&m.log, &[&header, &web]);
    f.assert_no_credentials_in_logs(&restarted.log, &[&header, &web]);
    for log in [&m.log, &restarted.log, &server.log] {
        assert!(
            !fs::read_to_string(log)
                .unwrap()
                .contains(initial["ciphertext"].as_str().unwrap())
        );
    }
    server.stop();
}
