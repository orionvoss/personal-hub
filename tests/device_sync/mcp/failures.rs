use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_sql_500_lost_commit_and_network_faults_replay_exact_request() {
    let f = Fixture::new();
    let header = f.add("mcp");
    let web = f.add("web");
    let mut server = Server::start(&f);
    let proxy = McpProxy::start(&server.address);
    let config = mcp_config(&f, &proxy.address, &header, "failures", true);
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    m.baseline().await;

    f.connection().execute_batch("CREATE TRIGGER mcp_test_failure BEFORE INSERT ON sync_changes BEGIN SELECT RAISE(ABORT,'private-body-marker'); END;").unwrap();
    let request =
        json!({"request_id":"frozen","id":"frozen","base_version":0,"data":event("冻结")});
    let failed = m.call("event_create", request.clone()).await;
    assert_eq!(failed["outcome"], "unknown");
    assert_eq!(failed["error"], "internal_error");
    assert_eq!(f.count("SELECT count(*) FROM events"), 0);
    assert_eq!(f.count("SELECT count(*) FROM event_requests"), 0);
    let other = m
        .call(
            "todo_create",
            json!({"request_id":"other","id":"other","base_version":0,"data":{"title":"blocked"}}),
        )
        .await;
    assert_eq!(other["error"], "pending_operation_blocks_writes");
    assert_eq!(f.count("SELECT count(*) FROM todos"), 0);
    assert_eq!(
        m.call("operation_status", json!({"request_id":"frozen"}))
            .await["outcome"],
        "unknown"
    );
    f.connection()
        .execute_batch("DROP TRIGGER mcp_test_failure")
        .unwrap();
    m.close().await;
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    assert_eq!(
        m.ok("connection_status", json!({})).await["pending_request_id"],
        "frozen"
    );
    let first = m
        .ok("retry_operation", json!({"request_id":"frozen"}))
        .await;
    assert_eq!(m.ok("event_create", request).await, first);
    assert_eq!(f.count("SELECT count(*) FROM events"), 1);
    assert_eq!(f.count("SELECT count(*) FROM sync_changes"), 1);

    let writes_before = proxy.writes.lock().unwrap().len();
    proxy.arm(2);
    let lost_request =
        json!({"request_id":"lost","id":"lost","base_version":0,"data":event("原始正文")});
    assert_eq!(
        m.call("event_create", lost_request).await["outcome"],
        "unknown"
    );
    assert_eq!(f.count("SELECT count(*) FROM events"), 2);
    assert_eq!(f.count("SELECT count(*) FROM event_requests"), 2);
    let stored_before =
        f.rows("SELECT request_json||response_json FROM event_requests WHERE request_id='lost'");
    // A later ordinary HTTP edit must not be merged into the old retry.
    let mut current =
        call(&f, &server, &web, "GET", "/events/lost", None).body["event"]["data"].clone();
    current["title"] = json!("网页较新版本");
    assert_eq!(
        call(
            &f,
            &server,
            &web,
            "PUT",
            "/events/lost",
            Some(&json!({"request_id":"web-new","base_version":1,"data":current}))
        )
        .status,
        200
    );
    m.close().await;
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    let old = m.ok("retry_operation", json!({"request_id":"lost"})).await;
    assert_eq!(old["event"]["version"], 1);
    assert_eq!(old["event"]["data"]["title"], "原始正文");
    assert_eq!(
        m.ok("event_get", json!({"id":"lost"})).await["event"]["data"]["title"],
        "网页较新版本"
    );
    {
        let sent = proxy.writes.lock().unwrap();
        assert_eq!(sent.len(), writes_before + 2);
        assert_eq!(sent[writes_before], sent[writes_before + 1]);
    }
    assert_eq!(f.count("SELECT count(*) FROM sync_changes"), 3);
    assert_eq!(
        f.rows("SELECT request_json||response_json FROM event_requests WHERE request_id='lost'"),
        stored_before
    );

    for (mode, id) in [(1, "network"), (4, "redirect"), (3, "timeout")] {
        proxy.arm(mode);
        let req = json!({"request_id":id,"id":id,"base_version":0,"data":event(id)});
        assert_eq!(m.call("event_create", req).await["outcome"], "unknown");
        assert_eq!(
            proxy
                .writes
                .lock()
                .unwrap()
                .iter()
                .filter(|(_, b)| serde_json::from_slice::<Value>(b).unwrap()["id"] == id)
                .count(),
            1,
            "no implicit HTTP retry"
        );
        let pending = m.ok("connection_status", json!({})).await;
        assert_eq!(pending["pending_request_id"], id);
        proxy
            .release
            .store(true, std::sync::atomic::Ordering::SeqCst);
        m.ok("retry_operation", json!({"request_id":id})).await;
    }
    assert_eq!(f.count("SELECT count(*) FROM events"), 5);
    assert_eq!(f.count("SELECT count(*) FROM sync_changes"), 6);
    assert!(!proxy.redirected.load(std::sync::atomic::Ordering::SeqCst));
    m.close().await;
    f.assert_no_credentials_in_logs(&m.log, &[&header]);
    assert!(
        !fs::read_to_string(&m.log)
            .unwrap()
            .contains("private-body-marker")
    );
    server.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_cancel_kill_concurrent_web_edit_and_generation_mismatch() {
    let f = Fixture::new();
    let header = f.add("mcp");
    let web = f.add("web");
    let mut server = Server::start(&f);
    let proxy = McpProxy::start(&server.address);
    let config = mcp_config(&f, &proxy.address, &header, "cancel", true);
    let mut raw = RawMcp::start(&f, &config);
    raw.initialize("2025-11-25");
    assert_eq!(
        raw.call(1, "baseline_sync", json!({}))["result"]["structuredContent"]["data"]["complete"],
        true
    );
    proxy.arm(3);
    raw.send(json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"event_create","arguments":{"request_id":"cancelled","id":"cancelled","base_version":0,"data":event("cancelled")}}}));
    proxy.wait_commit();
    raw.send(json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":2,"reason":"private-body-marker"}}));
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut request_id = 3;
    let cancelled = loop {
        let status = raw.call(request_id, "connection_status", json!({}));
        if status["result"]["structuredContent"]["error"] != "adapter_busy" {
            break status;
        }
        assert!(
            Instant::now() < deadline,
            "cancellation did not settle: {status}"
        );
        request_id += 1;
        thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(
        cancelled["result"]["structuredContent"]["data"]["pending_request_id"], "cancelled",
        "status after cancellation: {cancelled}"
    );
    assert_eq!(f.count("SELECT count(*) FROM events"), 1);
    raw.kill();
    proxy
        .release
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let mut next = RawMcp::start(&f, &config);
    next.initialize("2025-11-25");
    assert_eq!(
        next.call(
            1,
            "todo_create",
            json!({"request_id":"other","id":"other","base_version":0,"data":{"title":"blocked"}})
        )["result"]["structuredContent"]["error"],
        "pending_operation_blocks_writes"
    );
    let retried = next.call(2, "retry_operation", json!({"request_id":"cancelled"}));
    assert_eq!(
        retried["result"]["structuredContent"]["outcome"],
        "confirmed"
    );
    assert_eq!(f.count("SELECT count(*) FROM sync_changes"), 1);
    {
        let writes = proxy.writes.lock().unwrap();
        assert_eq!(writes[0], writes[1]);
    }
    next.kill();
    assert!(
        !fs::read_to_string(&raw.log)
            .unwrap()
            .contains("private-body-marker")
    );

    let conc_header = f.add("mcp-conc");
    let conc_config = mcp_config(&f, &proxy.address, &conc_header, "concurrency", true);
    let mut raw = RawMcp::start(&f, &conc_config);
    raw.initialize("2025-11-25");
    raw.call(1, "baseline_sync", json!({}));
    raw.call(
        2,
        "event_create",
        json!({"request_id":"race-seed","id":"race","base_version":0,"data":event("original")}),
    );
    proxy.arm(6);
    raw.send(json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"event_update","arguments":{"request_id":"race","id":"race","base_version":1,"patch":{"title":"MCP edit"}}}}));
    proxy.wait_commit();
    let mut data = event("web wins");
    data["description"] = json!("web description");
    assert_eq!(
        call(
            &f,
            &server,
            &web,
            "PUT",
            "/events/race",
            Some(&json!({"request_id":"web-race","base_version":1,"data":data}))
        )
        .status,
        200
    );
    proxy
        .release
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let result = raw.receive();
    assert_eq!(
        result["result"]["structuredContent"]["error"],
        "version_conflict"
    );
    assert_eq!(
        result["result"]["structuredContent"]["data"]["response"]["current"]["version"],
        2
    );
    assert_eq!(f.count("SELECT version FROM events WHERE id='race'"), 2);
    assert_eq!(
        call(&f, &server, &web, "GET", "/events/race", None).body["event"]["data"]["title"],
        "web wins"
    );
    let stored = f.rows("SELECT request_json FROM event_requests WHERE request_id='race'");
    assert_eq!(stored.len(), 1);
    assert!(stored[0].contains("private-body-marker"));
    assert!(!stored[0].contains("web description"));
    raw.kill();

    let gen_header = f.add("mcp-gen");
    let gen_config = mcp_config(&f, &proxy.address, &gen_header, "pending-generation", true);
    let mut m = Mcp::start(&f, &gen_config, ProtocolVersion::V_2025_11_25).await;
    m.baseline().await;
    proxy.arm(2);
    assert_eq!(
        m.call(
            "event_create",
            json!({"request_id":"old","id":"old","base_version":0,"data":event("old")})
        )
        .await["outcome"],
        "unknown"
    );
    let writes_before = proxy.writes.lock().unwrap().len();
    f.connection()
        .execute("UPDATE sync_history SET generation=?1", ["b".repeat(64)])
        .unwrap();
    let result = m.call("retry_operation", json!({"request_id":"old"})).await;
    assert_eq!(result["error"], "sync_generation_mismatch");
    assert_eq!(result["outcome"], "unknown");
    assert_eq!(proxy.writes.lock().unwrap().len(), writes_before);
    m.close().await;
    let mut restarted = Mcp::start(&f, &gen_config, ProtocolVersion::V_2025_11_25).await;
    assert_eq!(
        restarted
            .call("retry_operation", json!({"request_id":"old"}))
            .await["error"],
        "sync_generation_mismatch"
    );
    assert_eq!(proxy.writes.lock().unwrap().len(), writes_before);
    restarted.close().await;
    server.stop();
}
