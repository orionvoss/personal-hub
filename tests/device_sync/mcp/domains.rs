use super::*;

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
async fn mcp_material_large_note_bookmark_schema_and_version_checks() {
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
    // frozen-command limit.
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
    m.ok(
        "material_update",
        json!({"request_id":"choose-local","id":"note","base_version":2,"data":local}),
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
    m.ok("material_create",json!({"request_id":"recreate-local","id":"note-copy","base_version":0,"kind":"note","data":local})).await;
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
async fn mcp_mail_receive_only_catalog_and_explicit_sync_intent() {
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
        8
    );
    assert!(!tools.iter().any(|t| matches!(
        t.name.as_ref(),
        "mail_token"
            | "mail_login"
            | "mail_authorize"
            | "mail_drafts"
            | "mail_draft_create"
            | "mail_draft_update"
            | "mail_draft_delete"
    )));
    m.baseline().await;
    let accounts = m.ok("mail_accounts", json!({})).await;
    assert_eq!(
        accounts["items"][0]["data"]["status"],
        "authorization_required"
    );
    let payload = json!({"id":"graph","request_id":"receive"});
    assert_eq!(
        m.call("mail_sync", payload).await["error"],
        "invalid_arguments"
    );
    assert_eq!(f.count("SELECT count(*) FROM mail_sync_runs"), 0);
    super::super::mail::graph_connect(&f, &s, &web, &peer, "graph", json!({}));
    let payload = json!({"id":"graph","request_id":"receive","confirm":true});
    let accepted = m.ok("mail_sync", payload.clone()).await;
    assert_eq!(m.ok("mail_sync", payload).await, accepted);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let result = m.ok("mail_sync_status", json!({"id":"graph"})).await;
        if result["sync"]["state"] == "complete" {
            break;
        }
        assert!(Instant::now() < deadline, "{result}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let mail = m
        .ok("mail_messages", json!({"account_id":"graph","limit":1}))
        .await["items"][0]
        .clone();
    assert_eq!(
        m.ok(
            "mail_organize",
            json!({"request_id":"organize","id":mail["id"],"base_version":mail["version"],
        "local":{"read":true,"tags":["隔离"],"archived":true,"links":[]},"confirm":true})
        )
        .await["mail"]["data"]["local"]["archived"],
        true
    );
    let id = &mail["id"];
    let version = mail["version"].as_i64().unwrap() + 1;
    let trash = |key: &str, batch: Value| {
        call(
            &f,
            &s,
            &web,
            "POST",
            "/mail/trash",
            Some(&json!({"request_id":key,"batch":batch})),
        )
    };
    assert_eq!(
        trash("move", json!({"type":"trash","items":[[id,version]]})).status,
        200
    );
    m.baseline().await;
    assert_eq!(
        m.ok("mail_messages", json!({"tag":"隔离"})).await["items"],
        json!([])
    );
    for name in ["mail_get", "mail_message_content"] {
        assert_eq!(
            m.call(name, json!({"id":id})).await["error"],
            "mail_object_not_found"
        );
    }
    backup_ok(
        &f,
        "create",
        &f.db,
        Some(&f.directory.path().join("trash-live")),
    );
    assert_eq!(
        trash(
            "purge",
            json!({"type":"purge","items":[[id,version+1]],"confirm":true})
        )
        .status,
        200
    );
    m.baseline().await;
    peer.assert_clean();
    m.close().await;
    s.stop();
}
