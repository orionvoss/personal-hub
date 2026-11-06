use super::*;
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_account_login_manual_conflict_tools_and_unknown_result_resume_after_relogin() {
    let f = Fixture::new();
    initialize_owner(&f);
    let mut s = Server::start(&f);
    let proxy = McpProxy::start(&s.address);
    let config=f.header("account-mcp.json",&json!({"service_url":format!("http://{}",proxy.address),"state_dir":f.directory.path().join("account-state"),"allow_writes":true,"timeout_seconds":2}).to_string());
    let args = [
        "mcp",
        "login",
        "--config",
        config.to_str().unwrap(),
        "--username",
        "owner",
        "--password-stdin",
    ];
    assert!(password_command(&f, &args, OWNER_PASSWORD).status.success());
    let login_path = f.directory.path().join("account-state/login.json");
    let login: Value = serde_json::from_slice(&fs::read(&login_path).unwrap()).unwrap();
    assert!(
        !fs::read_to_string(&login_path)
            .unwrap()
            .contains(OWNER_PASSWORD)
    );
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    m.baseline().await;
    m.ok(
        "event_create",
        json!({"request_id":"seed","id":"meeting","base_version":0,"data":event("old")}),
    )
    .await;
    let other_login = account_login(&f, &s, None, true);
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
    assert_eq!(m.call("conflict_decide",json!({"request_id":"do-not-drop-completion","id":candidate,"expected_version":5,"choice":"recreate_local","new_id":"new-todo","confirm":true})).await["error"],"candidate_requires_explicit_new_record");
    assert_eq!(f.count("SELECT count(*) FROM todos WHERE id='new-todo'"), 0);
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
    assert!(
        !password_command(&f, &args, "incorrect-test-password")
            .status
            .success()
    );
    assert!(password_command(&f, &args, OWNER_PASSWORD).status.success());
    let current: Value = serde_json::from_slice(&fs::read(&login_path).unwrap()).unwrap();
    assert_eq!(current["client_id"], login["client_id"]);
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
