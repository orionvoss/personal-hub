use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_sdk_protocol_discovery_strict_schemas_and_runtime_readonly() {
    let f = Fixture::new();
    let header = f.add("mcp-read");
    let mut server = Server::start(&f);
    let config = mcp_config(&f, &server.address, &header, "reader", false);
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_06_18).await;
    assert_eq!(
        m.service
            .as_ref()
            .unwrap()
            .peer_info()
            .unwrap()
            .protocol_version,
        ProtocolVersion::V_2025_06_18
    );
    let tools = m.service.as_ref().unwrap().list_all_tools().await.unwrap();
    assert_eq!(tools.len(), 37);
    for tool in &tools {
        assert_eq!(tool.input_schema["additionalProperties"], false);
        assert!(tool.output_schema.is_some());
        jsonschema::validator_for(&Value::Object(tool.input_schema.as_ref().clone())).unwrap();
        jsonschema::validator_for(&Value::Object(
            tool.output_schema.as_ref().unwrap().as_ref().clone(),
        ))
        .unwrap();
        assert_eq!(
            tool.annotations.as_ref().unwrap().read_only_hint,
            Some(tool.name != "baseline_sync")
        );
    }
    let status = m.ok("connection_status", json!({})).await;
    assert_eq!(status["device"]["sync_protocol"], 14);
    assert_eq!(status["allow_writes"], false);
    assert_eq!(status["reference"]["time_zone"], "Asia/Hong_Kong");
    assert_eq!(
        m.call("connection_status", json!({"allow_writes":true}))
            .await["error"],
        "invalid_arguments"
    );
    for name in [
        "event_create",
        "account_delete",
        "bill_confirm",
        "retry_operation",
        "balance_adjust",
    ] {
        assert_eq!(
            m.call(name, json!({"allow_writes":true,"confirm":true}))
                .await["error"],
            "read_only"
        );
    }
    assert_eq!(f.count("SELECT count(*) FROM sync_changes"), 0);
    let output = jsonschema::validator_for(&Value::Object(
        tools
            .iter()
            .find(|t| t.name == "connection_status")
            .unwrap()
            .output_schema
            .as_ref()
            .unwrap()
            .as_ref()
            .clone(),
    ))
    .unwrap();
    assert!(output.is_valid(&m.call("connection_status", json!({})).await));
    m.close().await;
    f.assert_no_credentials_in_logs(&m.log, &[&header]);
    assert!(
        !fs::read_to_string(&m.log)
            .unwrap()
            .contains("private-body-marker")
    );
    server.stop();
}

#[test]
fn mcp_wire_lifecycle_stdout_purity_and_no_default_database() {
    let f = Fixture::new();
    let header=f.header("mock.header","Authorization: Bearer phub2.mock.0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\n");
    let config = mcp_config(&f, "127.0.0.1:1", &header, "offline", true);
    let mut raw = RawMcp::start(&f, &config);
    let init = raw.initialize("2025-11-25");
    assert_eq!(init["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(init["result"]["capabilities"], json!({"tools":{}}));
    raw.send(json!({"jsonrpc":"2.0","id":1,"method":"ping"}));
    assert_eq!(raw.receive()["result"], json!({}));
    raw.send(json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}));
    let list = raw.receive();
    assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 87);
    assert!(
        list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| !matches!(
                t["name"].as_str(),
                Some("execute" | "sql" | "shell" | "http")
            ))
    );
    let invalid = raw.call(
        3,
        "transaction_create",
        json!({"request_id":"a","id":"a","base_version":0,"data":{"amount":0.1}}),
    );
    assert_eq!(
        invalid["result"]["structuredContent"]["error"],
        "invalid_arguments"
    );
    let unknown = raw.call(4, "execute", json!({}));
    assert_eq!(unknown["error"]["code"], -32602);
    raw.send(json!({"jsonrpc":"2.0","id":5,"method":"tools/list","params":{"cursor":"forged"}}));
    assert_eq!(raw.receive()["error"]["code"], -32602);
    let status = raw.call(6, "connection_status", json!({}));
    assert_eq!(
        status["result"]["structuredContent"]["error"],
        "service_unavailable"
    );
    raw.kill();
    assert!(!f.db.exists());
    assert!(!f.directory.path().join("data").exists());
    f.assert_no_credentials_in_logs(&raw.log, &[&header]);
    assert!(fs::read_to_string(&raw.log).unwrap().is_empty());
}

#[test]
fn mcp_configuration_rejects_unsafe_origins_permissions_and_state_aliasing() {
    let f = Fixture::new();
    let header=f.header("mock.header","Authorization: Bearer phub2.mock.0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\n");
    let config = mcp_config(&f, "127.0.0.1:1", &header, "config", false);
    let original: Value = serde_json::from_slice(&fs::read(&config).unwrap()).unwrap();
    for url in [
        "http://example.com:3000",
        "http://127.0.0.1:3000/path",
        "http://user:secret@127.0.0.1:3000",
        "http://127.0.0.1:3000?token=secret",
        "https://hub.example.invalid/path",
        "https://hub.example.invalid/a/..",
        "https://user:secret@hub.example.invalid",
        "https://hub.example.invalid?token=secret",
        "https://hub.example.invalid#fragment",
        "http://localhost:3000",
    ] {
        let mut changed = original.clone();
        changed["service_url"] = json!(url);
        fs::write(&config, changed.to_string()).unwrap();
        let out = f
            .command()
            .args(["mcp", "--config"])
            .arg(&config)
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&out.stderr).contains("secret"));
    }
    fs::write(&config, original.to_string()).unwrap();
    fs::set_permissions(&config, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(
        !f.command()
            .args(["mcp", "--config"])
            .arg(&config)
            .output()
            .unwrap()
            .status
            .success()
    );
    fs::set_permissions(&config, fs::Permissions::from_mode(0o600)).unwrap();
    let mut raw = RawMcp::start(&f, &config);
    raw.initialize("2025-11-25");
    let out = f
        .command()
        .args(["mcp", "--config"])
        .arg(&config)
        .output()
        .unwrap();
    assert!(!out.status.success());
    raw.kill();
    let mut legacy_config = original.clone();
    legacy_config["credential_file"] = json!(header);
    fs::write(&config, legacy_config.to_string()).unwrap();
    assert!(
        !f.command()
            .args(["mcp", "--config"])
            .arg(&config)
            .output()
            .unwrap()
            .status
            .success()
    );
    // A syntactically valid new login must still fail to alias the existing
    // journal. Rejection of the removed configuration field is a separate check.
    fs::write(&config, original.to_string()).unwrap();
    let state_directory = f.directory.path().join("config-state");
    let before = fs::read(state_directory.join("state.json")).unwrap();
    let login_path = state_directory.join("login.json");
    let mut login: Value = serde_json::from_slice(&fs::read(&login_path).unwrap()).unwrap();
    login["client_id"] = json!("other");
    login["client_secret"] = json!("1".repeat(64));
    login["session_token"] = json!(format!("phub2.other.{}", "2".repeat(64)));
    fs::write(login_path, login.to_string()).unwrap();
    assert!(
        !f.command()
            .args(["mcp", "--config"])
            .arg(&config)
            .output()
            .unwrap()
            .status
            .success()
    );
    assert_eq!(
        fs::read(state_directory.join("state.json")).unwrap(),
        before
    );
    assert!(!f.db.exists());
    assert!(!f.directory.path().join("data").exists());
}
