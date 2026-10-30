use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_unknown_journal_corruption_or_missing_state_fails_closed_on_restart() {
    let f = Fixture::new();
    let header = f.add("mcp");
    let mut server = Server::start(&f);
    let proxy = McpProxy::start(&server.address);
    let config = mcp_config(&f, &proxy.address, &header, "integrity", true);
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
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
        .arg(&config)
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(rejected.stdout.is_empty());
    fs::remove_file(&path).unwrap();
    assert!(
        !f.command()
            .args(["mcp", "--config"])
            .arg(&config)
            .output()
            .unwrap()
            .status
            .success()
    );
    assert_eq!(proxy.writes.lock().unwrap().len(), 1);
    fs::write(&path, bytes).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let mut resumed = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    resumed
        .ok("retry_operation", json!({"request_id":"unknown"}))
        .await;
    assert_eq!(f.count("SELECT count(*) FROM sync_changes"), 1);
    resumed.close().await;
    server.stop();
}
