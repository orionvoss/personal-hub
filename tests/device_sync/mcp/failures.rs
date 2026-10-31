use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_real_sql_500_freezes_original_body_and_blocks_other_tools_until_retry() {
    let f = Fixture::new();
    let header = f.add("mcp");
    let mut server = Server::start(&f);
    let config = mcp_config(&f, &server.address, &header, "failure", true);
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
    let mut restarted = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    assert_eq!(
        restarted.ok("connection_status", json!({})).await["pending_request_id"],
        "frozen"
    );
    let first = restarted
        .ok("retry_operation", json!({"request_id":"frozen"}))
        .await;
    assert_eq!(restarted.ok("event_create", request).await, first);
    assert_eq!(f.count("SELECT count(*) FROM events"), 1);
    assert_eq!(f.count("SELECT count(*) FROM sync_changes"), 1);
    restarted.close().await;
    f.assert_no_credentials_in_logs(&m.log, &[&header]);
    assert!(
        !fs::read_to_string(&m.log)
            .unwrap()
            .contains("private-body-marker")
    );
    server.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_lost_commit_response_and_process_restart_replay_exact_original_request() {
    let f = Fixture::new();
    let header = f.add("mcp");
    let web = f.add("web");
    let mut server = Server::start(&f);
    let proxy = McpProxy::start(&server.address);
    let config = mcp_config(&f, &proxy.address, &header, "loss", true);
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    m.baseline().await;
    proxy.arm(2);
    let request =
        json!({"request_id":"lost","id":"lost","base_version":0,"data":event("原始正文")});
    assert_eq!(
        m.call("event_create", request.clone()).await["outcome"],
        "unknown"
    );
    assert_eq!(f.count("SELECT count(*) FROM events"), 1);
    assert_eq!(f.count("SELECT count(*) FROM event_requests"), 1);
    let stored_before = f.rows("SELECT request_json||response_json FROM event_requests");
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
    let mut restarted = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    let old = restarted
        .ok("retry_operation", json!({"request_id":"lost"}))
        .await;
    assert_eq!(old["event"]["version"], 1);
    assert_eq!(old["event"]["data"]["title"], "原始正文");
    assert_eq!(
        restarted.ok("event_get", json!({"id":"lost"})).await["event"]["data"]["title"],
        "网页较新版本"
    );
    {
        let sent = proxy.writes.lock().unwrap();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0], sent[1]);
    }
    assert_eq!(f.count("SELECT count(*) FROM sync_changes"), 2);
    assert!(
        f.rows("SELECT request_json||response_json FROM event_requests")
            .contains(&stored_before[0])
    );
    restarted.close().await;
    server.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_drop_before_send_redirect_and_timeout_remain_unknown_without_automatic_retry() {
    let f = Fixture::new();
    let header = f.add("mcp");
    let mut server = Server::start(&f);
    let proxy = McpProxy::start(&server.address);
    let config = mcp_config(&f, &proxy.address, &header, "network", true);
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    m.baseline().await;
    for (mode, id) in [(1, "network"), (4, "redirect"), (3, "timeout")] {
        proxy.arm(mode);
        let request = json!({"request_id":id,"id":id,"base_version":0,"data":event(id)});
        assert_eq!(m.call("event_create", request).await["outcome"], "unknown");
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
    assert_eq!(f.count("SELECT count(*) FROM events"), 3);
    assert_eq!(f.count("SELECT count(*) FROM sync_changes"), 3);
    assert!(!proxy.redirected.load(std::sync::atomic::Ordering::SeqCst));
    m.close().await;
    server.stop();
}

#[test]
fn mcp_cancel_after_commit_and_killed_adapter_retain_same_operation_across_restart() {
    let f = Fixture::new();
    let header = f.add("mcp");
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
    // MCP may suppress the cancelled request's response. Query the durable slot
    // through a new request; cancellation is not evidence of rollback. The
    // notification does not acknowledge that the handler released its lock.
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
    server.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_lost_result_then_generation_change_never_resends_old_body() {
    let f = Fixture::new();
    let header = f.add("mcp");
    let mut server = Server::start(&f);
    let proxy = McpProxy::start(&server.address);
    let config = mcp_config(&f, &proxy.address, &header, "pending-generation", true);
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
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
    f.connection()
        .execute("UPDATE sync_history SET generation=?1", ["b".repeat(64)])
        .unwrap();
    let result = m.call("retry_operation", json!({"request_id":"old"})).await;
    assert_eq!(result["error"], "sync_generation_mismatch");
    assert_eq!(result["outcome"], "unknown");
    assert_eq!(proxy.writes.lock().unwrap().len(), 1);
    m.close().await;
    let mut restarted = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    assert_eq!(
        restarted
            .call("retry_operation", json!({"request_id":"old"}))
            .await["error"],
        "sync_generation_mismatch"
    );
    assert_eq!(proxy.writes.lock().unwrap().len(), 1);
    restarted.close().await;
    server.stop();
}

#[test]
fn mcp_concurrent_web_edit_between_read_and_commit_returns_current_version_without_overwrite() {
    let f = Fixture::new();
    let header = f.add("mcp");
    let web = f.add("web");
    let mut server = Server::start(&f);
    let proxy = McpProxy::start(&server.address);
    let config = mcp_config(&f, &proxy.address, &header, "concurrency", true);
    let mut raw = RawMcp::start(&f, &config);
    raw.initialize("2025-11-25");
    raw.call(1, "baseline_sync", json!({}));
    raw.call(
        2,
        "event_create",
        json!({"request_id":"create","id":"event","base_version":0,"data":event("original")}),
    );
    proxy.arm(6);
    raw.send(json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"event_update","arguments":{"request_id":"race","id":"event","base_version":1,"patch":{"title":"MCP edit"}}}}));
    proxy.wait_commit();
    let mut data = event("web wins");
    data["description"] = json!("web description");
    assert_eq!(
        call(
            &f,
            &server,
            &web,
            "PUT",
            "/events/event",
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
    assert_eq!(f.count("SELECT version FROM events WHERE id='event'"), 2);
    assert_eq!(
        call(&f, &server, &web, "GET", "/events/event", None).body["event"]["data"]["title"],
        "web wins"
    );
    let stored = f.rows("SELECT request_json FROM event_requests WHERE request_id='race'");
    assert_eq!(stored.len(), 1);
    assert!(stored[0].contains("private-body-marker"));
    assert!(!stored[0].contains("web description"));
    raw.kill();
    server.stop();
}
