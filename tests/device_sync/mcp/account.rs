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
    assert!(!fs::read_to_string(&login_path).unwrap().contains(&key));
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
