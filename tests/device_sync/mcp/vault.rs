use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};

fn header_data() -> Value {
    json!({"format":1,"vault_id":"mcp-vault","key_id":"mcp-key",
        "kdf":{"name":"PBKDF2","hash":"SHA-256","iterations":600000,"salt":STANDARD.encode([21u8;16])},
        "wrap":{"iv":STANDARD.encode([22u8;12]),"ciphertext":STANDARD.encode([23u8;48])}})
}
fn item_data(revision: &str, byte: u8) -> Value {
    json!({"format":1,"vault_id":"mcp-vault","key_id":"mcp-key","revision_id":revision,
        "iv":STANDARD.encode([byte;12]),"ciphertext":STANDARD.encode([byte;32])})
}
fn metadata_only(value: &Value) {
    let text = value.to_string();
    for prohibited in ["ciphertext", "revision_id", "PBKDF2", "wrap", "mcp-key"] {
        assert!(
            !text.contains(prohibited),
            "vault body escaped through MCP: {prohibited}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_vault_metadata_only_and_generic_decisions_cannot_operate_on_secrets() {
    let f = Fixture::new();
    let header = f.add("vault-mcp");
    let web = f.add("vault-web");
    let mut server = Server::start(&f);
    assert_eq!(
        call(
            &f,
            &server,
            &web,
            "POST",
            "/vault/header",
            Some(&json!({"request_id":"initialize","base_version":0,"data":header_data()}))
        )
        .status,
        200
    );
    let initial = item_data("initial", 24);
    assert_eq!(
        call(
            &f,
            &server,
            &web,
            "POST",
            "/vault/items",
            Some(&json!({"request_id":"entry","id":"entry","base_version":0,"data":initial}))
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &f,
            &server,
            &web,
            "PUT",
            "/vault/items/entry",
            Some(&json!({"request_id":"remote","base_version":1,"data":item_data("remote",25)}))
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &f,
            &server,
            &header,
            "PUT",
            "/vault/items/entry",
            Some(&json!({"request_id":"stale","base_version":1,"data":item_data("local",26)}))
        )
        .body["error"],
        "version_conflict"
    );
    let config = mcp_config(&f, &server.address, &header, "vault-metadata", true);
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    // Mcp::call validates every structured result against its discovered outputSchema.
    let tools = m.service.as_ref().unwrap().list_all_tools().await.unwrap();
    assert_eq!(
        tools
            .iter()
            .filter(|t| t.name.starts_with("vault_"))
            .map(|t| t.name.as_ref())
            .collect::<Vec<_>>(),
        vec!["vault_status"]
    );
    assert!(!tools.iter().any(|t| matches!(
        t.name.as_ref(),
        "execute" | "http" | "sql" | "vault_unlock" | "vault_get" | "vault_search"
    )));
    let baseline = m.ok("baseline_sync", json!({"page_size":1})).await;
    assert_eq!(baseline["complete"], true);
    assert_eq!(baseline["snapshot_count"], 2);
    metadata_only(&baseline);
    let status = m.ok("vault_status", json!({})).await;
    assert_eq!(status["initialized"], true);
    assert_eq!(status["item_count"], 1);
    assert_eq!(status["unresolved_conflict_count"], 1);
    assert_eq!(status["lock_state"], "unknown");
    metadata_only(&status);
    let list = m.ok("conflict_list", json!({})).await;
    metadata_only(&list);
    let id = list["conflicts"][0]["id"].clone();
    let details = m.ok("conflict_get", json!({"id":id})).await;
    assert_eq!(details["conflict"]["browser_required"], true);
    assert_eq!(details["conflict"]["current"]["version"], 2);
    assert_eq!(details["conflict"]["command"], json!({}));
    metadata_only(&details);
    let denied=m.call("conflict_decide",json!({"request_id":"generic-keep","id":id,"expected_version":2,"choice":"keep_remote","confirm":true})).await;
    assert_eq!(denied["error"], "vault_browser_required");
    metadata_only(&denied);
    assert_eq!(f.count("SELECT count(*) FROM sync_decisions"), 0);
    let id = id.as_str().unwrap();
    assert_eq!(call(&f,&server,&header,"POST",&format!("/vault/conflicts/{id}/decision"),Some(&json!({"decision_id":"browser-keep","expected_version":2,"action":"keep_remote","confirm":true}))).status,200);
    let denied=m.call("conflict_apply",json!({"request_id":"generic-apply","id":id,"decision_id":"browser-keep","confirm":true})).await;
    assert_eq!(denied["error"], "vault_browser_required");
    metadata_only(&denied);
    assert_eq!(
        f.count("SELECT count(*) FROM sync_decisions WHERE result_status IS NULL"),
        1
    );
    assert_eq!(
        f.count("SELECT count(*) FROM sync_conflicts WHERE resolved=0"),
        1
    );
    assert_eq!(
        call(
            &f,
            &server,
            &header,
            "POST",
            &format!("/vault/conflicts/{id}/apply"),
            Some(&json!({"decision_id":"browser-keep"}))
        )
        .status,
        200
    );
    let resolved = m.ok("conflict_get", json!({"id":id})).await;
    assert_eq!(resolved["conflict"]["resolved"], true);
    metadata_only(&resolved);
    m.close().await;
    let state_path = f.directory.path().join("vault-metadata-state/state.json");
    let state_text = fs::read_to_string(&state_path).unwrap();
    let state: Value = serde_json::from_str(&state_text).unwrap();
    let before_cursor = state["cursor"].as_i64().unwrap();
    assert_eq!(state["snapshots"]["vault:entry"]["version"], 2);
    assert_eq!(state["snapshots"]["vault:entry"]["metadata_format"], 1);
    for prohibited in ["\"ciphertext\"", "\"wrap\"", "\"kdf\"", "\"revision_id\""] {
        assert!(
            !state_text.contains(prohibited),
            "vault cipher field persisted in MCP cache: {prohibited}"
        );
    }
    assert_eq!(call(&f,&server,&web,"PUT","/vault/items/entry",Some(&json!({"request_id":"while-closed","base_version":2,"data":item_data("restart",27)}))).status,200);
    let mut restarted = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    let continued = restarted.ok("baseline_sync", json!({"page_size":1})).await;
    assert_eq!(continued["complete"], true);
    assert_eq!(continued["applied"], 1);
    assert!(continued["cursor"].as_i64().unwrap() > before_cursor);
    metadata_only(&continued);
    restarted.close().await;
    let state_text = fs::read_to_string(&state_path).unwrap();
    let state: Value = serde_json::from_str(&state_text).unwrap();
    assert_eq!(state["snapshots"]["vault:entry"]["version"], 3);
    for prohibited in ["\"ciphertext\"", "\"wrap\"", "\"kdf\"", "\"revision_id\""] {
        assert!(!state_text.contains(prohibited));
    }
    f.assert_no_credentials_in_logs(&m.log, &[&header, &web]);
    f.assert_no_credentials_in_logs(&restarted.log, &[&header, &web]);
    for log in [&m.log, &restarted.log, &server.log] {
        assert!(
            !fs::read_to_string(log)
                .unwrap()
                .contains(initial["ciphertext"].as_str().unwrap())
        );
    }
    server.stop();
}
