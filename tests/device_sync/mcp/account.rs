use super::*;

pub(super) fn login_args(config: &Path) -> [&str; 5] {
    [
        "mcp",
        "login",
        "--config",
        config.to_str().unwrap(),
        "--access-key-stdin",
    ]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_first_login_is_exclusive_before_any_journal_exists() {
    use std::sync::atomic::Ordering;

    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let mut s = Server::start(&f);
    let proxy = McpProxy::start(&s.address);
    let config = adapter_config(&f, &proxy.address, "exclusive", true);
    let args = login_args(&config);
    proxy.arm(6);
    let (first, competing) = thread::scope(|scope| {
        let first = scope.spawn(|| login_command(&f, &args, &key));
        proxy.wait_commit();
        let competing = login_command(&f, &args, &key);
        proxy.release.store(true, Ordering::SeqCst);
        (first.join().unwrap(), competing)
    });
    assert!(first.status.success());
    assert!(!competing.status.success());
    assert!(competing.stdout.is_empty());
    assert_eq!(f.count("SELECT count(*) FROM devices"), 1);
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    m.baseline().await;
    let occupied = login_command(&f, &args, &key);
    assert!(!occupied.status.success());
    assert!(occupied.stdout.is_empty());
    assert_eq!(f.count("SELECT attempts FROM owner_login_limit"), 1);
    m.ok("connection_status", json!({})).await;
    m.close().await;
    s.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_account_login_manual_conflict_tools_and_unknown_result_resume_after_relogin() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let mut s = Server::start(&f);
    let proxy = McpProxy::start(&s.address);
    let config = adapter_config(&f, &proxy.address, "account", true);
    let args = login_args(&config);
    assert!(login_command(&f, &args, &key).status.success());
    let login_path = f.directory.path().join("account-state/login.json");
    let login: Value = serde_json::from_slice(&fs::read(&login_path).unwrap()).unwrap();
    let saved_login = fs::read_to_string(&login_path).unwrap();
    assert!(!saved_login.contains(&key));
    assert!(!saved_login.contains(&auth_key(&key)));
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    m.baseline().await;
    m.ok(
        "event_create",
        json!({"request_id":"seed","id":"meeting","base_version":0,"data":event("old")}),
    )
    .await;
    let other_login = key_login(&f, &s, &key, None, true);
    let other = program_header(&f, &other_login);
    let mut remote = event("old");
    remote["location"] = json!("online location");
    assert_eq!(
        call(
            &f,
            &s,
            &other,
            "PUT",
            "/events/meeting",
            Some(&json!({"request_id":"online","base_version":1,"data":remote}))
        )
        .status,
        200
    );
    let failed=m.call("event_update",json!({"request_id":"offline","id":"meeting","base_version":1,"patch":{"title":"local title"}})).await;
    assert_eq!(failed["error"], "version_conflict");
    let list = m.ok("conflict_list", json!({})).await;
    assert_eq!(list["conflicts"].as_array().unwrap().len(), 1);
    let id = list["conflicts"][0]["id"].clone();
    let review = m.ok("conflict_get", json!({"id":id})).await;
    assert_eq!(review["conflict"]["local"]["data"]["title"], "local title");
    let stale = m.call("conflict_decide",json!({"request_id":"stale-review","id":id,"expected_version":1,"choice":"use_local","confirm":true})).await;
    assert_eq!(stale["error"], "version_conflict");
    assert_eq!(stale["data"]["reread_tool"], "conflict_get");
    let live = m.call("conflict_decide",json!({"request_id":"live-recreate","id":id,"expected_version":2,"choice":"recreate_local","new_id":"new-meeting","confirm":true})).await;
    assert_eq!(live["error"], "recreate_requires_tombstone");
    assert_eq!(m.call("conflict_decide",json!({"request_id":"bad","id":id,"expected_version":2,"choice":"use_local","confirm":false})).await["error"],"invalid_arguments");
    m.ok("conflict_decide",json!({"request_id":"choose-local","id":id,"expected_version":2,"choice":"use_local","confirm":true})).await;
    assert_eq!(f.count("SELECT version FROM events WHERE id='meeting'"), 2);
    m.close().await;
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    let applied = m
        .ok(
            "conflict_apply",
            json!({"request_id":"apply","id":id,"decision_id":"choose-local","confirm":true}),
        )
        .await;
    assert_eq!(applied["result"]["event"]["version"], 3);
    assert_eq!(
        call(&f, &s, &other, "GET", "/events/meeting", None).body["event"]["data"]["title"],
        "local title"
    );
    // An original partial HTTP command has a full local candidate. Choosing
    // that candidate must not silently keep a competing completion field.
    assert_eq!(
        call(
            &f,
            &s,
            &other,
            "POST",
            "/todos",
            Some(
                &json!({"request_id":"seed-todo","id":"manual-todo","base_version":0,"title":"old"})
            )
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &other,
            "PUT",
            "/todos/manual-todo/completion",
            Some(&json!({"request_id":"remote-completion","base_version":1,"completed":true}))
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &other,
            "PUT",
            "/todos/manual-todo/title",
            Some(&json!({"request_id":"partial-title","base_version":1,"title":"chosen"}))
        )
        .status,
        409
    );
    let candidate = m.ok("conflict_list", json!({})).await["conflicts"][0]["id"].clone();
    m.ok("conflict_decide",json!({"request_id":"full-todo","id":candidate,"expected_version":2,"choice":"use_local","confirm":true})).await;
    m.ok(
        "conflict_apply",
        json!({"request_id":"apply-todo","id":candidate,"decision_id":"full-todo","confirm":true}),
    )
    .await;
    let todo = call(&f, &s, &other, "GET", "/todos/manual-todo", None).body["todo"].clone();
    assert_eq!(todo["title"], "chosen");
    assert_eq!(todo["completed"], false);
    assert_eq!(todo["version"], 3);
    assert_eq!(
        call(
            &f,
            &s,
            &other,
            "PUT",
            "/todos/manual-todo/completion",
            Some(&json!({"request_id":"completed-todo","base_version":3,"completed":true}))
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &other,
            "DELETE",
            "/todos/manual-todo",
            Some(&json!({"request_id":"deleted-todo","base_version":4}))
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &other,
            "PUT",
            "/todos/manual-todo/title",
            Some(
                &json!({"request_id":"deleted-edit","base_version":4,"title":"retain completion"})
            )
        )
        .status,
        409
    );
    let candidate = m.ok("conflict_list", json!({})).await["conflicts"][0]["id"].clone();
    m.ok("conflict_decide",json!({"request_id":"do-not-drop-completion","id":candidate,"expected_version":5,"choice":"recreate_local","new_id":"new-todo","confirm":true})).await;
    m.ok("conflict_apply",json!({"request_id":"apply-completed-copy","id":candidate,"decision_id":"do-not-drop-completion","confirm":true})).await;
    let copy = m.ok("todo_get", json!({"id":"new-todo"})).await;
    assert_eq!(copy["todo"]["completed"], true);
    assert!(copy["todo"].get("completed_at").is_none());
    assert_eq!(copy["todo"]["title"], "retain completion");
    // Existing owned proxy really discards the committed HTTP response.
    proxy.arm(2);
    let request = json!({"request_id":"unknown","id":"unknown","base_version":0,"data":event("must appear once")});
    assert_eq!(
        m.call("event_create", request.clone()).await["outcome"],
        "unknown"
    );
    proxy.wait_commit();
    let state_path = f.directory.path().join("account-state/state.json");
    let before: Value = serde_json::from_slice(&fs::read(&state_path).unwrap()).unwrap();
    let frozen = before["operations"]["unknown"].clone();
    m.close().await;
    assert!(f.admin(&["owner", "revoke-all"]).status.success());
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    assert_eq!(
        m.call("retry_operation", json!({"request_id":"unknown"}))
            .await["error"],
        "unauthorized"
    );
    m.close().await;
    assert!(!login_command(&f, &args, WRONG_KEY).status.success());
    let rotated = owner_key(&f, "rotate");
    assert!(!login_command(&f, &args, &key).status.success());
    assert!(login_command(&f, &args, &rotated).status.success());
    let current: Value = serde_json::from_slice(&fs::read(&login_path).unwrap()).unwrap();
    assert_eq!(current["client_id"], login["client_id"]);
    assert_eq!(current["client_secret"], login["client_secret"]);
    assert_ne!(current["session_token"], login["session_token"]);
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    let retried = m
        .ok("retry_operation", json!({"request_id":"unknown"}))
        .await;
    assert_eq!(retried["event"]["version"], 1);
    assert_eq!(f.count("SELECT count(*) FROM events WHERE id='unknown'"), 1);
    let after: Value = serde_json::from_slice(&fs::read(&state_path).unwrap()).unwrap();
    for field in ["body", "path", "method", "generation", "arguments"] {
        assert_eq!(after["operations"]["unknown"][field], frozen[field]);
    }
    m.close().await;
    drop(proxy);
    s.stop();
}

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
