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
