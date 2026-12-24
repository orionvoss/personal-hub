use super::*;

const PAGE_BYTES: usize = 1024 * 1024;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_revocation_generation_and_journal_corruption_fail_closed() {
    let f = Fixture::new();
    let header = f.add("mcp");
    let mut server = Server::start(&f);
    let proxy = McpProxy::start(&server.address);
    let j_config = mcp_config(&f, &proxy.address, &header, "integrity", true);
    let mut m = Mcp::start(&f, &j_config, ProtocolVersion::V_2025_11_25).await;
    m.baseline().await;
    proxy.arm(2);
    assert_eq!(
        m.call(
            "event_create",
            json!({"request_id":"unknown","id":"unknown","base_version":0,"data":event("original")})
        )
        .await["outcome"],
        "unknown"
    );
    m.close().await;
    let path = f.directory.path().join("integrity-state/state.json");
    let bytes = fs::read(&path).unwrap();
    let mut state: Value = serde_json::from_slice(&bytes).unwrap();
    state["operations"]["unknown"]["body"] =
        json!("{\"request_id\":\"unknown\",\"body\":\"corrupted\"}");
    fs::write(&path, state.to_string()).unwrap();
    let rejected = f
        .command()
        .args(["mcp", "--config"])
        .arg(&j_config)
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(rejected.stdout.is_empty());
    fs::remove_file(&path).unwrap();
    assert!(
        !f.command()
            .args(["mcp", "--config"])
            .arg(&j_config)
            .output()
            .unwrap()
            .status
            .success()
    );
    assert_eq!(proxy.writes.lock().unwrap().len(), 1);
    fs::write(&path, bytes).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let mut resumed = Mcp::start(&f, &j_config, ProtocolVersion::V_2025_11_25).await;
    resumed
        .ok("retry_operation", json!({"request_id":"unknown"}))
        .await;
    assert_eq!(f.count("SELECT count(*) FROM object_changes"), 1);
    resumed.close().await;

    let revoked = f.add("revoked-device");
    let config = mcp_config(&f, &server.address, &revoked, "auth", true);
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    m.baseline().await;
    let request =
        json!({"request_id":"created","id":"event","base_version":0,"data":event("created")});
    m.ok("event_create", request.clone()).await;
    assert!(f.revoke_session("revoked-device"));
    assert_eq!(
        m.call("event_create", request.clone()).await["error"],
        "unauthorized"
    );
    m.close().await;
    let mut restarted = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    assert_eq!(
        restarted
            .call("retry_operation", json!({"request_id":"created"}))
            .await["error"],
        "unauthorized"
    );
    restarted.close().await;
    let second = f.add("new-device");
    let config2 = mcp_config(&f, &server.address, &second, "generation", true);
    let mut second_m = Mcp::start(&f, &config2, ProtocolVersion::V_2025_11_25).await;
    second_m.baseline().await;
    second_m
        .ok(
            "event_create",
            json!({"request_id":"second","id":"second","base_version":0,"data":event("second")}),
        )
        .await;
    // Test-only SQL in the fixture; production has no generation/fault control.
    f.connection()
        .execute("UPDATE database_state SET generation=?1", ["a".repeat(64)])
        .unwrap();
    assert_eq!(
        second_m
            .call("retry_operation", json!({"request_id":"second"}))
            .await["error"],
        "sync_generation_mismatch"
    );
    second_m.close().await;
    server.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_restore_full_five_type_five_finance_baseline_persists_every_page_before_ack() {
    let f = Fixture::new();
    let header = f.add("mcp");
    let web = f.add("web");
    let mut server = Server::start(&f);
    let config = mcp_config(&f, &server.address, &header, "source", true);
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    m.baseline().await;
    assert_eq!(
        push(
            &f,
            &server,
            &web,
            &put("project", "project", 0, "ordinary data")
        )
        .status,
        200
    );
    wallet(&m).await;
    m.ok("todo_create",json!({"request_id":"todo","id":"todo","base_version":0,"data":{"title":"todo","deadline":{"type":"date","date":"2024-01-01"}}})).await;
    m.ok(
        "event_create",
        json!({"request_id":"event","id":"event","base_version":0,"data":event("event")}),
    )
    .await;
    m.ok(
        "event_delete",
        json!({"request_id":"deleted","id":"event","base_version":1,"confirm":true}),
    )
    .await;
    m.ok("series_create",json!({"request_id":"series","id":"series","base_version":0,"data":event("series"),"rule":rule()})).await;
    m.ok("budget_create",json!({"request_id":"budget","id":"budget","base_version":0,"data":{"month":"2024-01","currency":"CNY","limit":"1.00000001"}})).await;
    m.ok("bill_create",json!({"request_id":"bill","id":"bill","base_version":0,"start_month":"2024-01","terms":terms(1),"end_date":null})).await;
    let p = m
        .ok("bill_period_get", json!({"id":"bill","month":"2024-01"}))
        .await;
    let confirmation=m.ok("bill_confirm",json!({"request_id":"confirmation","id":p["period"]["id"],"base_version":0,"plan_id":"bill","plan_version":1,"month":"2024-01","account_version":1,"transaction":transaction("0.00000001"),"confirm":true})).await;
    let high = f.count("SELECT max(sequence) FROM object_changes");
    assert_eq!(high, 10);
    let artifact = f.directory.path().join("baseline-backup");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    m.close().await;
    server.stop();
    let restored = restore_fixture(&artifact, "recovered");
    let new_header = restored.add("mcp-recovered");
    let mut restored_server = Server::start(&restored);
    let restored_config = mcp_config(
        &restored,
        &restored_server.address,
        &new_header,
        "baseline",
        true,
    );
    let proxy = McpProxy::start(&restored_server.address);
    // The owner-selected origin may be a test proxy; bind this fresh state to it.
    let mut contents: Value = serde_json::from_slice(&fs::read(&restored_config).unwrap()).unwrap();
    contents["service_url"] = json!(format!("http://{}", proxy.address));
    fs::write(&restored_config, contents.to_string()).unwrap();
    let auth_path = restored.directory.path().join("baseline-state/login.json");
    let mut auth: Value = serde_json::from_slice(&fs::read(&auth_path).unwrap()).unwrap();
    auth["service_url"] = contents["service_url"].clone();
    fs::write(auth_path, auth.to_string()).unwrap();
    let mut client = Mcp::start(&restored, &restored_config, ProtocolVersion::V_2025_11_25).await;
    assert_eq!(
        client.ok("connection_status", json!({})).await["writes_ready"],
        true
    );
    proxy.arm(5);
    assert_eq!(
        client
            .call("baseline_sync", json!({"max_pages":1,"page_size":1}))
            .await["error"],
        "invalid_baseline"
    );
    let partial = client
        .ok("baseline_sync", json!({"max_pages":1,"page_size":1}))
        .await;
    assert_eq!(partial["complete"], false);
    assert_eq!(partial["cursor"], 1);
    client.close().await;
    let state_path = restored.directory.path().join("baseline-state/state.json");
    let partial_state: Value = serde_json::from_slice(&fs::read(&state_path).unwrap()).unwrap();
    assert_eq!(
        partial_state["snapshots"]["project:project"]["data"]["description"],
        "ordinary data"
    );
    assert_eq!(partial_state["baseline_complete"], false);
    let mut restarted =
        Mcp::start(&restored, &restored_config, ProtocolVersion::V_2025_11_25).await;
    let before_period = restarted
        .ok("baseline_sync", json!({"max_pages":8,"page_size":1}))
        .await;
    assert_eq!(before_period["complete"], false);
    assert_eq!(before_period["cursor"], 9);
    assert_eq!(
        restarted.ok("connection_status", json!({})).await["writes_ready"],
        true
    );
    restarted.close().await;
    let mut restarted =
        Mcp::start(&restored, &restored_config, ProtocolVersion::V_2025_11_25).await;
    restarted.ok("connection_status", json!({})).await;
    assert_eq!(
        restarted.ok("baseline_sync", json!({"page_size":1})).await["complete"],
        true
    );
    let state: Value = serde_json::from_slice(&fs::read(state_path).unwrap()).unwrap();
    let snapshots = state["snapshots"].as_object().unwrap();
    for key in [
        "project:project",
        "todo:todo",
        "event:event",
        "series:series",
        "finance:wallet",
        "finance:budget",
        "finance:bill",
    ] {
        assert!(snapshots.contains_key(key));
    }
    assert_eq!(snapshots["event:event"]["deleted"], true);
    for change in confirmation["changes"].as_array().unwrap() {
        let key = format!("finance:{}", change["finance"]["id"].as_str().unwrap());
        assert_eq!(snapshots[&key], change["finance"]);
    }
    let status = restarted.ok("connection_status", json!({})).await;
    assert_eq!(status["writes_ready"], true);
    assert_ne!(status["pinned_generation"], json!(f.generation()));
    restarted.ok("todo_update",json!({"request_id":"after-recovery","id":"todo","base_version":1,"patch":{"completed":true}})).await;
    restarted.close().await;
    restored_server.stop();
}

fn seed(f: &Fixture, s: &Server, writer: &Path, content: &str) {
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
}

fn check_http_pages(f: &Fixture, s: &Server, reader: &Path, content: &str) {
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
        assert_eq!(page.body["high_watermark"], 10);
        let changes = page.body["changes"].as_array().unwrap();
        assert!(!changes.is_empty());
        if pages == 0 {
            assert_eq!(changes.len(), 2, "wire escaping must determine page size");
            assert_eq!(page.body["has_more"], true);
            assert_eq!(pull(f, s, reader, 2, 200).status, 200);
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
            assert_eq!(kind, "material");
            assert!(
                snapshot["data"]["content"] == content,
                "escaped note was truncated"
            );
        }
        assert_eq!(page.body["next_cursor"], cursor);
        pages += 1;
        if page.body["has_more"] == false {
            break;
        }
        assert!(pages < 10);
    }
    assert_eq!(cursor, 10);
    assert_eq!(ids.len(), 10);
    assert!(pages > 1);
    let empty = pull(f, s, reader, cursor, 200);
    assert_eq!(empty.status, 200);
    assert_eq!(
        empty.body,
        json!({"changes":[],"next_cursor":10,"has_more":false,"high_watermark":10})
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_byte_pages_bound_escaped_notes_and_resume_from_checkpoint() {
    let f = Fixture::new();
    let writer = f.add("page-writer");
    let reader = f.add("page-reader");
    let adapter = f.add("page-mcp");
    let mut server = Server::start(&f);
    let content = "\u{1}".repeat(65_536);
    seed(&f, &server, &writer, &content);
    check_http_pages(&f, &server, &reader, &content);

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
    let mut restarted = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    restarted.ok("connection_status", json!({})).await;
    let complete = restarted
        .ok("baseline_sync", json!({"page_size":200}))
        .await;
    assert_eq!(complete["complete"], true);
    assert_eq!(complete["cursor"], 10);
    assert_eq!(complete["applied"], 8);
    assert_eq!(complete["snapshot_count"], 10);
    let final_state: Value = serde_json::from_slice(&fs::read(state_path).unwrap()).unwrap();
    for number in 0..10 {
        assert!(
            final_state["snapshots"][format!("material:note-{number:02}")]["data"]["content"]
                == content,
            "restart lost a note"
        );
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
