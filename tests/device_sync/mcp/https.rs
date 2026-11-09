use super::*;
use openssl::{
    asn1::Asn1Time,
    hash::MessageDigest,
    pkey::PKey,
    rsa::Rsa,
    ssl::{SslAcceptor, SslMethod},
    x509::{X509, X509NameBuilder, extension::SubjectAlternativeName},
};
use std::{
    net::TcpListener,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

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
    let body = json!({"access_key":key});
    let loopback = f.header(
        "http-login.headers",
        &format!("Origin: http://{}\nX-Personal-Hub-Login: 1\n", s.address),
    );
    assert_eq!(
        call(&f, &s, &loopback, "POST", "/auth/login", Some(&body)).status,
        401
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
