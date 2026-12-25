use super::*;
use openssl::{
    asn1::Asn1Time,
    hash::MessageDigest,
    pkey::PKey,
    rsa::Rsa,
    ssl::{SslAcceptor, SslMethod},
    x509::{X509, X509NameBuilder, extension::SubjectAlternativeName},
};
use rmcp::model::ProtocolVersion;
use std::{
    net::TcpListener,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

mod account;
mod domains;
mod finance;
mod recovery;
mod time;

fn event(title: &str) -> Value {
    json!({"title":title,"description":"private-body-marker","location":"地点","time":{"type":"timed","start_at":"2024-11-03T05:30:00.000000001Z","end_at":"2024-11-03T06:30:00.000000002Z","time_zone":"America/New_York"}})
}

fn rule() -> Value {
    json!({"frequency":"monthly","interval":1,"weekdays":[],"ending":{"type":"count","count":5}})
}

fn terms(day: u32) -> Value {
    json!({"name":"账单","day":day,"kind":"expense","currency":"CNY","endpoint":"cny","amount":"0.00000001","category":"周期","note":"private-body-marker","included_in_budget":true})
}

fn transaction(amount: &str) -> Value {
    json!({"kind":"expense","date":"2024-01-01","minute":"23:59","from":{"endpoint":"cny","amount":amount},"to":null,"category":"分类","note":"private-body-marker","included_in_budget":true})
}

async fn wallet(m: &Mcp) {
    m.ok("account_create",json!({"request_id":"wallet","id":"wallet","base_version":0,"confirm":true,"data":{"name":"账户","currencies":[{"id":"cny","currency":"CNY","initial":"100","start_date":"0001-01-01"},{"id":"usd","currency":"USD","initial":"10","start_date":"0001-01-01"}]}})).await;
}

fn tls_edge(f: &Fixture) -> (SslAcceptor, PathBuf) {
    let key = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
    let mut name = X509NameBuilder::new().unwrap();
    name.append_entry_by_text("CN", "Personal Hub test edge")
        .unwrap();
    let name = name.build();
    let mut cert = X509::builder().unwrap();
    cert.set_version(2).unwrap();
    cert.set_subject_name(&name).unwrap();
    cert.set_issuer_name(&name).unwrap();
    cert.set_pubkey(&key).unwrap();
    cert.set_not_before(&Asn1Time::days_from_now(0).unwrap())
        .unwrap();
    cert.set_not_after(&Asn1Time::days_from_now(1).unwrap())
        .unwrap();
    let san = SubjectAlternativeName::new()
        .dns("localhost")
        .build(&cert.x509v3_context(None, None))
        .unwrap();
    cert.append_extension(san).unwrap();
    cert.sign(&key, MessageDigest::sha256()).unwrap();
    let cert = cert.build();
    let path = f.directory.path().join("tls-test-trust.pem");
    fs::write(&path, cert.to_pem().unwrap()).unwrap();
    let mut tls = SslAcceptor::mozilla_intermediate_v5(SslMethod::tls_server()).unwrap();
    tls.set_certificate(&cert).unwrap();
    tls.set_private_key(&key).unwrap();
    (tls.build(), path)
}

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
    assert_eq!(tools.len(), 33);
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
    assert_eq!(
        status["context"]["sync_protocol"],
        SYNC_PROTOCOL.parse::<i64>().unwrap()
    );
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
    assert_eq!(f.count("SELECT count(*) FROM object_changes"), 0);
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
    assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 76);
    assert!(
        !list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| matches!(tool["name"].as_str(), Some("execute" | "http" | "sql")))
    );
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
    let log = fs::read_to_string(&raw.log).unwrap();
    assert!(log.contains("component=mcp operation=send code=service_unavailable"));
    assert!(log.contains("operation=call_tool tool=transaction_create"));
    assert!(!log.contains("amount") && !log.contains("request_id"));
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_uses_https_origin_with_certificate_and_hostname_verification() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let origin = format!("https://localhost:{port}");
    let mut command = f.command();
    command.env("PERSONAL_HUB_PUBLIC_ORIGIN", &origin);
    let mut s = Server::start_command(&f, command);
    let (tls, trust) = tls_edge(&f);
    let handshakes = Arc::new(AtomicUsize::new(0));
    let accepted = handshakes.clone();
    let _edge = McpProxy::start_on(listener, &s.address, move |socket| {
        tls.accept(socket).ok().inspect(|_| {
            accepted.fetch_add(1, Ordering::SeqCst);
        })
    });
    let config = adapter_config_for(&f, &origin, "https", true);
    let wrong_host =
        adapter_config_for(&f, &format!("https://127.0.0.1:{port}"), "wrong-host", true);
    let trusted = || {
        let mut command = f.command();
        command.env("SSL_CERT_FILE", &trust);
        command
    };
    for (command, config) in [(f.command(), &config), (trusted(), &wrong_host)] {
        let login = login_command_with(command, &account::login_args(config), &key);
        assert!(!login.status.success());
        assert!(login.stdout.is_empty());
    }
    assert_eq!(handshakes.load(Ordering::SeqCst), 0);
    assert_eq!(f.count("SELECT attempts FROM owner_login_limit"), 0);
    let body = json!({"auth_key":auth_key(&key)});
    let loopback = f.header(
        "http-login.headers",
        &format!("Origin: http://{}\nX-Personal-Hub-Login: 1\n", s.address),
    );
    assert_eq!(
        call(&f, &s, &loopback, "POST", "/auth/login", Some(&body)).status,
        404
    );
    let cert = reqwest::Certificate::from_pem(&fs::read(&trust).unwrap()).unwrap();
    let client = reqwest::Client::builder()
        .tls_backend_native()
        .tls_certs_merge([cert])
        .no_proxy()
        .build()
        .unwrap();
    let browser = client
        .post(format!("{origin}/auth/login"))
        .header("Cookie", browser_entry(&f))
        .header("Origin", &origin)
        .header("X-Personal-Hub-Login", "1")
        .json(&body)
        .send()
        .await
        .unwrap();
    assert!(browser.status().is_success());
    let cookie = browser.headers()["set-cookie"].to_str().unwrap();
    assert!(cookie.starts_with("__Host-phub_session="));
    for flag in ["HttpOnly", "Secure", "SameSite=Strict", "Path=/"] {
        assert!(cookie.contains(flag));
    }
    assert!(
        browser
            .json::<Value>()
            .await
            .unwrap()
            .get("session_token")
            .is_none()
    );
    assert!(
        login_command_with(trusted(), &account::login_args(&config), &key)
            .status
            .success()
    );
    let mut m = Mcp::start_command(&f, &config, ProtocolVersion::V_2025_11_25, trusted()).await;
    m.ok("connection_status", json!({})).await;
    m.baseline().await;
    m.ok("event_create", json!({"request_id":"https-write","id":"https-event","base_version":0,"data":event("secure transport")})).await;
    assert_eq!(
        f.count("SELECT version FROM events WHERE id='https-event'"),
        1
    );
    m.close().await;
    s.stop();
}
