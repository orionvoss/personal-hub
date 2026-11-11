use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};

const PAGE_BYTES: usize = 1024 * 1024;

fn seed(f: &Fixture, s: &Server, writer: &Path, content: &str, ciphertext: &str) {
    for number in 0..10 {
        let id = format!("note-{number:02}");
        let response = call(
            f,
            s,
            writer,
            "POST",
            "/materials/commands",
            Some(&json!({
                "request_id":id,"material_id":id,"base_version":0,
                "operation":{"type":"create","kind":"note","data":{
                    "title":id,"collection":"","tags":[],"links":[],
                    "content":content,"url":null,"file":null}}
            })),
        );
        assert_eq!(response.status, 200, "large note creation failed");
    }
    let response = call(
        f,
        s,
        writer,
        "POST",
        "/vault/header",
        Some(&json!({
            "request_id":"header","base_version":0,"data":{
                "format":1,"vault_id":"page-vault","key_id":"page-key",
                "kdf":{"name":"PBKDF2","hash":"SHA-256","iterations":600000,"salt":STANDARD.encode([1u8;16])},
                "wrap":{"iv":STANDARD.encode([2u8;12]),"ciphertext":STANDARD.encode([3u8;48])}}
        })),
    );
    assert_eq!(response.status, 200);
    // Structural ciphertext only: these tests exercise paging, not AEAD.
    for number in 0..14 {
        let id = format!("item-{number:02}");
        let response = call(
            f,
            s,
            writer,
            "POST",
            "/vault/items",
            Some(&json!({
                "request_id":id,"id":id,"base_version":0,"data":{
                    "format":1,"vault_id":"page-vault","key_id":"page-key","revision_id":id,
                    "iv":STANDARD.encode([number as u8;12]),"ciphertext":ciphertext}
            })),
        );
        assert_eq!(response.status, 200, "maximum ciphertext creation failed");
    }
}

fn check_http_pages(f: &Fixture, s: &Server, reader: &Path, content: &str, ciphertext: &str) {
    let mut cursor = 0;
    let mut pages = 0;
    let mut ids = std::collections::BTreeSet::new();
    loop {
        let page = pull(f, s, reader, cursor, 200);
        assert_eq!(page.status, 200);
        assert!(
            page.bytes.len() <= PAGE_BYTES,
            "sync page exceeded byte budget"
        );
        assert_eq!(page.body["high_watermark"], 25);
        let changes = page.body["changes"].as_array().unwrap();
        assert!(!changes.is_empty());
        if pages == 0 {
            assert_eq!(changes.len(), 2, "wire escaping must determine page size");
            assert_eq!(page.body["has_more"], true);
            assert_eq!(
                f.count("SELECT baseline_seen_cursor FROM devices WHERE id='page-reader'"),
                2
            );
            let too_early = call(
                f,
                s,
                reader,
                "POST",
                "/sync/ack",
                Some(&json!({"cursor":3})),
            );
            assert_eq!(too_early.status, 409);
            assert_eq!(too_early.body["error"], "baseline_required");
            assert_eq!(
                f.count("SELECT acknowledged_cursor FROM devices WHERE id='page-reader'"),
                0
            );
            assert_eq!(pull(f, s, reader, 2, 200).status, 409);
            assert!(
                pull(f, s, reader, 0, 200).bytes == page.bytes,
                "unacked page changed"
            );
        }
        for change in changes {
            cursor += 1;
            assert_eq!(change["sequence"], cursor);
            let kind = change["entity_type"].as_str().unwrap();
            let snapshot = &change[kind];
            assert!(ids.insert(snapshot["id"].as_str().unwrap().to_owned()));
            if kind == "material" {
                assert!(
                    snapshot["data"]["content"] == content,
                    "escaped note was truncated"
                );
            } else if snapshot["kind"] == "item" {
                assert!(
                    snapshot["data"]["ciphertext"] == ciphertext,
                    "ciphertext was truncated"
                );
            }
        }
        assert_eq!(page.body["next_cursor"], cursor);
        assert_eq!(
            f.count("SELECT baseline_seen_cursor FROM devices WHERE id='page-reader'"),
            cursor
        );
        assert_eq!(
            call(
                f,
                s,
                reader,
                "POST",
                "/sync/ack",
                Some(&json!({"cursor":cursor}))
            )
            .status,
            200
        );
        pages += 1;
        if page.body["has_more"] == false {
            break;
        }
        assert!(pages < 25);
    }
    assert_eq!(cursor, 25);
    assert_eq!(ids.len(), 25);
    assert!(pages > 1);
    assert_eq!(
        f.count("SELECT baseline_required FROM devices WHERE id='page-reader'"),
        0
    );
    let empty = pull(f, s, reader, cursor, 200);
    assert_eq!(empty.status, 200);
    assert_eq!(
        empty.body,
        json!({"changes":[],"next_cursor":25,"has_more":false,"high_watermark":25})
    );

    let mut after = String::new();
    let mut found = Vec::new();
    loop {
        let path = if after.is_empty() {
            "/vault/items?limit=100".to_owned()
        } else {
            format!("/vault/items?limit=100&after={after}")
        };
        let page = call(f, s, reader, "GET", &path, None);
        assert_eq!(page.status, 200);
        assert!(
            page.bytes.len() <= PAGE_BYTES,
            "vault page exceeded byte budget"
        );
        assert_eq!(page.body["sequence"], 25);
        let items = page.body["items"].as_array().unwrap();
        assert!(!items.is_empty());
        if after.is_empty() {
            assert_eq!(items.len(), 11);
            assert_eq!(page.body["has_more"], true);
        }
        for item in items {
            assert!(
                item["data"]["ciphertext"] == ciphertext,
                "listed ciphertext changed"
            );
            found.push(item["id"].as_str().unwrap().to_owned());
        }
        if page.body["has_more"] == false {
            assert!(page.body["next_after"].is_null());
            break;
        }
        after = page.body["next_after"].as_str().unwrap().to_owned();
        assert_eq!(found.last(), Some(&after));
        assert!(found.len() < 14);
    }
    assert_eq!(
        found,
        (0..14).map(|n| format!("item-{n:02}")).collect::<Vec<_>>()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_byte_pages_bound_escaped_notes_and_ciphertext_and_resume_durable_ack() {
    let f = Fixture::new();
    let writer = f.add("page-writer");
    let reader = f.add("page-reader");
    let adapter = f.add("page-mcp");
    let mut server = Server::start(&f);
    let content = "\u{1}".repeat(65_536);
    let ciphertext = STANDARD.encode(vec![4u8; 65_552]);
    seed(&f, &server, &writer, &content, &ciphertext);
    // Pin a required baseline, so fetching a lookahead row must never authorize
    // acking it. Only complete returned changes can update baseline_seen_cursor.
    f.connection()
        .execute("UPDATE sync_history SET baseline_sequence=25,restored_from_generation=lower(hex(zeroblob(32))),restored_from_backup=lower(hex(zeroblob(32))),restored_at_utc='2024-01-01T00:00:00.000000000Z'", [])
        .unwrap();
    f.connection().execute("UPDATE devices SET baseline_required=1,baseline_seen_cursor=-1 WHERE id IN('page-reader','page-mcp')", []).unwrap();
    check_http_pages(&f, &server, &reader, &content, &ciphertext);

    let config = mcp_config(&f, &server.address, &adapter, "byte-pages", false);
    let mut client = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    let partial = client
        .ok("baseline_sync", json!({"page_size":200,"max_pages":1}))
        .await;
    assert_eq!(partial["complete"], false);
    assert_eq!(partial["cursor"], 2);
    assert_eq!(partial["applied"], 2);
    client.close().await;
    let state_path = f.directory.path().join("byte-pages-state/state.json");
    let saved: Value = serde_json::from_slice(&fs::read(&state_path).unwrap()).unwrap();
    assert_eq!(saved["cursor"], 2);
    assert_eq!(saved["snapshots"].as_object().unwrap().len(), 2);
    assert!(
        saved["snapshots"]["material:note-01"]["data"]["content"] == content,
        "checkpoint lost the complete page"
    );
    // Recreate the supported crash window: durable page exists, server ack did
    // not arrive. Restart must ack that page before fetching later snapshots.
    f.connection()
        .execute(
            "UPDATE devices SET acknowledged_cursor=0 WHERE id='page-mcp'",
            [],
        )
        .unwrap();
    let mut restarted = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    restarted.ok("connection_status", json!({})).await;
    assert_eq!(
        f.count("SELECT acknowledged_cursor FROM devices WHERE id='page-mcp'"),
        2
    );
    let complete = restarted
        .ok("baseline_sync", json!({"page_size":200}))
        .await;
    assert_eq!(complete["complete"], true);
    assert_eq!(complete["cursor"], 25);
    assert_eq!(complete["applied"], 23);
    assert_eq!(complete["snapshot_count"], 25);
    assert_eq!(
        f.count("SELECT acknowledged_cursor FROM devices WHERE id='page-mcp'"),
        25
    );
    assert_eq!(
        f.count("SELECT baseline_required FROM devices WHERE id='page-mcp'"),
        0
    );
    let final_state: Value = serde_json::from_slice(&fs::read(state_path).unwrap()).unwrap();
    for number in 0..10 {
        assert!(
            final_state["snapshots"][format!("material:note-{number:02}")]["data"]["content"]
                == content,
            "restart lost a note"
        );
    }
    for number in 0..14 {
        let snapshot = &final_state["snapshots"][format!("vault:item-{number:02}")];
        assert_eq!(snapshot["metadata_format"], 1);
        assert_eq!(snapshot["version"], 1);
        assert!(snapshot.get("data").is_none());
    }
    assert_eq!(
        restarted
            .ok("baseline_sync", json!({"page_size":200}))
            .await["applied"],
        0
    );
    restarted.close().await;
    server.stop();
}
