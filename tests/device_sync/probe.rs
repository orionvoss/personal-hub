//! Comprehensive end-to-end integration tests for the sixth module 「探针」:
//! - Main server self-collection
//! - Multi-agent registration, reporting, cross-agent isolation, revocation
//! - Deduplication, traffic continuity across restart & counter resets
//! - Controlled loopback net quality, service check & IP quality mock flows
//! - Exact multi-currency billing & settings API key masking
//! - Isolated backup/restore and non-interference with business sync cursor

use super::*;
use std::io::{BufRead, BufReader};
use std::net::TcpListener;

fn spawn_mock_http<F>(
    handler: F,
) -> (
    String,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
    std::thread::JoinHandle<()>,
)
where
    F: Fn(&str) -> (u16, &'static str, String) + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_flag = std::sync::Arc::clone(&stop);
    let handler = std::sync::Arc::new(handler);
    let handle = std::thread::spawn(move || {
        while !stop_flag.load(std::sync::atomic::Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut first = String::new();
                    if reader.read_line(&mut first).is_ok() {
                        loop {
                            let mut line = String::new();
                            if reader.read_line(&mut line).is_err()
                                || line == "\r\n"
                                || line == "\n"
                                || line.is_empty()
                            {
                                break;
                            }
                        }
                        let path = first.split_whitespace().nth(1).unwrap_or("/");
                        let (code, ctype, body) = handler(path);
                        let resp = format!(
                            "HTTP/1.1 {code} OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.flush();
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(15));
                }
                Err(_) => break,
            }
        }
    });
    (format!("http://{addr}"), stop, handle)
}

fn spawn_tcp_sink() -> (
    String,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
    std::thread::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_flag = std::sync::Arc::clone(&stop);
    let handle = std::thread::spawn(move || {
        while !stop_flag.load(std::sync::atomic::Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => drop(stream),
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });
    (addr.to_string(), stop, handle)
}

fn raw_http(
    addr: &str,
    method: &str,
    path: &str,
    bearer: Option<&str>,
    body: Option<&Value>,
) -> (u16, Value) {
    let mut cmd = Command::new("curl");
    cmd.args(["--noproxy", "*", "-sS", "-i", "-X", method]);
    if let Some(tok) = bearer {
        cmd.args(["-H", &format!("Authorization: Bearer {tok}")]);
    }
    let body_str = body.map(|b| serde_json::to_string(b).unwrap());
    if let Some(ref bs) = body_str {
        cmd.args(["-H", "Content-Type: application/json", "--data-binary", bs]);
    }
    cmd.arg(format!("http://{addr}{path}"));
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "curl failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    let (head, raw_body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status = head
        .lines()
        .next()
        .unwrap_or("")
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    let json_val = serde_json::from_str(raw_body).unwrap_or_else(|_| json!({ "raw": raw_body }));
    (status, json_val)
}

#[test]
fn probe_end_to_end_isolation_dedup_ip_billing_and_backup() {
    let f = Fixture::new();
    let owner_hdr = f.add("probe-owner");
    let before_seq = f.count("SELECT COALESCE(MAX(sequence),0) FROM sync_changes");

    let (mock_url, stop_mock, mock_thread) = spawn_mock_http(|path| {
        if path.starts_with("/ip/ipapi_is/") {
            (200, "application/json", r#"{"location":{"country":"Hong Kong","country_code":"HK","city":"Hong Kong"},"asn":{"asn":13335,"org":"TestNet"},"company":{"name":"TestHost","type":"hosting"},"is_datacenter":true,"is_proxy":false,"is_vpn":false,"is_tor":false,"is_abuser":false}"#.to_owned())
        } else if path.starts_with("/ip/abuseipdb/") {
            (
                429,
                "application/json",
                r#"{"errors":[{"detail":"quota"}]}"#.to_owned(),
            )
        } else if path.starts_with("/ip/ipregistry/") {
            (500, "application/json", r#"{"error":"down"}"#.to_owned())
        } else if path.starts_with("/ip/") {
            (200, "application/json", r#"{"success":true,"country":"Japan","country_code":"JP","region":"Tokyo","city":"Tokyo","connection":{"asn":2497,"org":"MockISP","isp":"MockISP"}}"#.to_owned())
        } else if path == "/ipv4" {
            (200, "text/plain", "203.0.113.10\n".to_owned())
        } else {
            (404, "text/plain", "missing".to_owned())
        }
    });
    let (tcp_addr, stop_tcp, tcp_thread) = spawn_tcp_sink();
    let net_override = json!([
        {"id":"ct-bj","carrier":"telecom","region":"bj","ip_version":4,"addr":tcp_addr},
        {"id":"cu-bj","carrier":"unicom","region":"bj","ip_version":4,"addr":tcp_addr},
        {"id":"cm-bj","carrier":"mobile","region":"bj","ip_version":4,"addr":tcp_addr}
    ])
    .to_string();

    let mut cmd = f.command();
    cmd.env("PERSONAL_HUB_PROBE_DISABLE_AUTO", "0")
        .env("PERSONAL_HUB_PROBE_ALLOW_LOOPBACK_TEST", "1")
        .env("PERSONAL_HUB_PROBE_IP_MOCK_BASE", &mock_url)
        .env("PERSONAL_HUB_PROBE_SERVICE_MOCK_BASE", &mock_url)
        .env(
            "PERSONAL_HUB_PROBE_PUBLIC_IPV4_URL",
            format!("{mock_url}/ipv4"),
        )
        .env("PERSONAL_HUB_PROBE_NET_TARGETS_JSON", &net_override);
    let mut s = Server::start_command(&f, cmd);

    // 1. Owner API requires auth; unauthenticated gets 401.
    let unauth = request(&f, &s.address, None, "GET", "/probe/api/overview", None);
    assert_eq!(unauth.status, 401);

    // 2. Main server self-collection creates local-hub and records real metrics.
    let mut local_ready = false;
    for _ in 0..40 {
        let ov = request(
            &f,
            &s.address,
            Some(&owner_hdr),
            "GET",
            "/probe/api/overview",
            None,
        );
        assert_eq!(ov.status, 200);
        if let Some(servers) = ov.body["servers"].as_array()
            && servers
                .iter()
                .any(|x| x["id"] == "local-hub" && x["metrics"].is_object())
        {
            local_ready = true;
            break;
        }
        thread::sleep(Duration::from_millis(150));
    }
    assert!(
        local_ready,
        "local-hub must self-collect metrics without a duplicate agent"
    );

    // 3. Create two remote servers with distinct multi-currency billing & quotas.
    let c1 = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "POST",
        "/probe/api/servers",
        Some(&json!({
            "id": "hk-01",
            "name": "香港 01",
            "region_code": "HK",
            "region_label": "香港",
            "notes":"原备注",
            "traffic_quota_gb": 100.0,
            "traffic_reset_day": 1,
            "traffic_mode": "both",
            "billing": {
                "price": "120.0001",
                "currency": "USD",
                "cycle": "annual",
                "expires_at": "2027-12-01"
            }
        })),
    );
    assert_eq!(c1.status, 201);
    let tok1 = c1.body["enrollment_token"].as_str().unwrap().to_owned();

    let c2 = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "POST",
        "/probe/api/servers",
        Some(&json!({
            "id": "cn-01",
            "name": "北京 01",
            "region_code": "CN",
            "region_label": "北京",
            "billing": {
                "price": "0",
                "currency": "CNY",
                "cycle": "annual",
                "expires_at": "2027-06-01"
            }
        })),
    );
    assert_eq!(c2.status, 201);
    let tok2 = c2.body["enrollment_token"].as_str().unwrap().to_owned();

    // 4. Register both agents; verify one-time enrollment token cannot be reused.
    let (r1_st, r1_body) = raw_http(
        &s.address,
        "POST",
        "/probe/agent/register",
        None,
        Some(&json!({"server_id":"hk-01","enrollment_token":tok1,"agent_version":"0.1.0"})),
    );
    assert_eq!(r1_st, 200);
    let dev_tok1 = r1_body["device_token"].as_str().unwrap().to_owned();
    assert!(dev_tok1.starts_with("phubp.hk-01."));

    let (reuse_st, _) = raw_http(
        &s.address,
        "POST",
        "/probe/agent/register",
        None,
        Some(&json!({"server_id":"hk-01","enrollment_token":tok1,"agent_version":"0.1.0"})),
    );
    assert_eq!(
        reuse_st, 401,
        "one-time enrollment token must be rejected after use"
    );

    let (r2_st, r2_body) = raw_http(
        f.address_or(&s.address),
        "POST",
        "/probe/agent/register",
        None,
        Some(&json!({"server_id":"cn-01","enrollment_token":tok2,"agent_version":"0.1.0"})),
    );
    assert_eq!(r2_st, 200);
    let dev_tok2 = r2_body["device_token"].as_str().unwrap().to_owned();

    // 5. Cross-agent isolation: hk-01 token cannot report as cn-01 or read owner APIs.
    let (cross_st, _) = raw_http(
        &s.address,
        "POST",
        "/probe/agent/report",
        Some(&dev_tok1),
        Some(&json!({"server_id":"cn-01","agent_version":"0.1.0","items":[]})),
    );
    assert_eq!(cross_st, 401);
    let (owner_deny, _) = raw_http(
        &s.address,
        "GET",
        "/probe/api/overview",
        Some(&dev_tok1),
        None,
    );
    assert_eq!(owner_deny, 401);

    // 6. Report ingestion, deduplication, counter reset, and reboot continuity.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let metrics = |rx: u64, tx: u64| {
        json!({
            "cpu_pct": 25.0, "cpu_steal_pct": 0.5, "load1": 0.2, "load5": 0.15, "load15": 0.1,
            "mem_total_bytes": 2147483648u64, "mem_avail_bytes": 1073741824u64, "mem_used_bytes": 1073741824u64, "mem_used_pct": 50.0,
            "swap_total_bytes": 1073741824u64, "swap_free_bytes": 966367641u64, "swap_used_bytes": 107374183u64, "swap_used_pct": 10.0,
            "uptime_secs": 3600u64,
            "disk_total_bytes": 42949672960u64, "disk_used_bytes": 10737418240u64, "disk_avail_bytes": 32212254720u64, "disk_used_pct": 25.0,
            "nics": [{"name":"eth0","rx_bytes":rx,"tx_bytes":tx}],
            "net_rx_bytes_total": rx, "net_tx_bytes_total": tx
        })
    };
    let batch1 = json!({
        "server_id": "hk-01",
        "agent_version": "0.1.0",
        "items": [
            {"report_id":"r1","ts":now-240,"boot_id":"b1","metrics":metrics(1000, 500),"public_ips":{"ipv4":"203.0.113.10"}},
            {"report_id":"r2","ts":now-120,"boot_id":"b1","metrics":metrics(2500, 1100)}
        ]
    });
    let (st1, ack1) = raw_http(
        &s.address,
        "POST",
        "/probe/agent/report",
        Some(&dev_tok1),
        Some(&batch1),
    );
    assert_eq!(st1, 200);
    assert_eq!(ack1["accepted"], 2);
    assert_eq!(ack1["deduplicated"], 0);

    // Replay exact same report_ids -> must deduplicate and NOT double traffic.
    let (st_dup, ack_dup) = raw_http(
        &s.address,
        "POST",
        "/probe/agent/report",
        Some(&dev_tok1),
        Some(&batch1),
    );
    assert_eq!(st_dup, 200);
    assert_eq!(ack_dup["accepted"], 0);
    assert_eq!(ack_dup["deduplicated"], 2);

    // Reboot (boot_id b1 -> b2) and lower counters: delta must be full new counter value (400 rx, 200 tx).
    let batch2 = json!({
        "server_id": "hk-01",
        "agent_version": "0.1.0",
        "items": [
            {"report_id":"r3","ts":now-60,"boot_id":"b2","metrics":metrics(400, 200)},
            // Same boot counter reset (400 -> 150 rx, 200 -> 50 tx)
            {"report_id":"r4","ts":now-10,"boot_id":"b2","metrics":metrics(150, 50)}
        ]
    });
    let (st2, ack2) = raw_http(
        &s.address,
        "POST",
        "/probe/agent/report",
        Some(&dev_tok1),
        Some(&batch2),
    );
    assert_eq!(st2, 200);
    assert_eq!(ack2["accepted"], 2);

    let det = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "GET",
        "/probe/api/servers/hk-01",
        None,
    );
    assert_eq!(det.status, 200);
    // Total rx delta = (2500-1000) + 400 + 150 = 2050; tx delta = (1100-500) + 200 + 50 = 850
    assert_eq!(det.body["traffic"]["cycle"]["rx_bytes"], 2050);
    assert_eq!(det.body["traffic"]["cycle"]["tx_bytes"], 850);
    assert_eq!(det.body["traffic"]["cycle"]["billed_bytes"], 2900);

    // 7. API key sealing/masking & IP quality multi-source statuses.
    let key_put = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "PUT",
        "/probe/api/api-keys",
        Some(&json!({"provider":"abuseipdb","api_key":"secret-abuse-token-9876"})),
    );
    assert_eq!(key_put.status, 200);
    assert_eq!(key_put.body["hint"], "••••9876");
    let settings = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "GET",
        "/probe/api/settings",
        None,
    );
    assert_eq!(settings.status, 200);
    assert!(
        !serde_json::to_string(&settings.body)
            .unwrap()
            .contains("secret-abuse-token")
    );

    // Wait briefly for IP quality lookup triggered by hk-01 IPv4 observation.
    let mut ip_ok = false;
    for _ in 0..30 {
        let d = request(
            &f,
            &s.address,
            Some(&owner_hdr),
            "GET",
            "/probe/api/servers/hk-01",
            None,
        );
        let rows = d.body["ip_quality"]["current"].as_array().unwrap();
        if rows
            .iter()
            .any(|r| r["source"] == "ipapi_is" && r["status"] == "ok")
            && rows
                .iter()
                .any(|r| r["source"] == "abuseipdb" && r["status"] == "quota_exceeded")
            && rows
                .iter()
                .any(|r| r["source"] == "ipregistry" && r["status"] == "failed")
        {
            ip_ok = true;
            break;
        }
        thread::sleep(Duration::from_millis(150));
    }
    assert!(
        ip_ok,
        "expected ok / quota_exceeded / failed IP quality statuses"
    );

    // Change hk-01 IPv4 -> old IP rows must no longer be marked current.
    let batch_ip = json!({
        "server_id": "hk-01",
        "agent_version": "0.1.0",
        "items": [
            {"report_id":"r5","ts":now,"boot_id":"b2","public_ips":{"ipv4":"198.51.100.77"}}
        ]
    });
    let (stip, _) = raw_http(
        &s.address,
        "POST",
        "/probe/agent/report",
        Some(&dev_tok1),
        Some(&batch_ip),
    );
    assert_eq!(stip, 200);
    let mut new_ip_ok = false;
    for _ in 0..30 {
        let d = request(
            &f,
            &s.address,
            Some(&owner_hdr),
            "GET",
            "/probe/api/servers/hk-01",
            None,
        );
        let rows = d.body["ip_quality"]["current"].as_array().unwrap();
        if !rows.is_empty() && rows.iter().all(|r| r["ip"] == "198.51.100.77") {
            new_ip_ok = true;
            break;
        }
        thread::sleep(Duration::from_millis(150));
    }
    assert!(
        new_ip_ok,
        "changing public IP must replace stale current IP snapshots"
    );

    // 8. PUT preserves omitted fields, including quota, and clearing is durable.
    let update = |payload| {
        request(
            &f,
            &s.address,
            Some(&owner_hdr),
            "PUT",
            "/probe/api/servers/hk-01",
            Some(&payload),
        )
        .status
    };
    let get = |id: &str| {
        request(
            &f,
            &s.address,
            Some(&owner_hdr),
            "GET",
            &format!("/probe/api/servers/{id}"),
            None,
        )
        .body["server"]
            .clone()
    };
    assert_eq!(update(json!({"name":"renamed"})), 200);
    let hk = get("hk-01");
    assert_eq!(hk["billing"]["price"], "120.0001");
    assert_eq!(hk["billing"]["currency"], "USD");
    assert_eq!(hk["billing"]["expires_at"], "2027-12-01");
    assert_eq!(hk["notes"], "原备注");
    assert_eq!(hk["traffic_quota_bytes"], 100_i64 << 30);
    assert_eq!(get("cn-01")["billing"]["price"], "0.00");
    assert_eq!(get("cn-01")["billing"]["currency"], "CNY");
    for _ in 0..2 {
        assert_eq!(
            update(json!({"name":"renamed","notes":"","billing":{"price":null}})),
            200
        );
        let server = get("hk-01");
        assert_eq!(server["notes"], "");
        assert!(server["billing"]["price"].is_null());
        assert_eq!(server["billing"]["cycle"], "annual");
    }
    for (n, obs) in [
        json!({"ipv6_error":"no_route","local_ipv6":["2001:db8::1"]}),
        json!({"ipv6":"2001:db8::2"}),
        json!({"ipv6_error":"timeout"}),
        json!({"ipv6":"2001:db8::2"}),
    ]
    .into_iter()
    .enumerate()
    {
        let report = json!({"server_id":"hk-01","agent_version":"test","items":[{
            "report_id":format!("v6-{n}"),"ts":now,"boot_id":"b2","public_ips":obs
        }]});
        assert_eq!(
            raw_http(
                &s.address,
                "POST",
                "/probe/agent/report",
                Some(&dev_tok1),
                Some(&report)
            )
            .0,
            200
        );
        let server = get("hk-01");
        assert_eq!(server["ipv6_error"], obs["ipv6_error"]);
        if n == 0 {
            assert_eq!(server["local_ipv6"], obs["local_ipv6"]);
            assert!(server["ipv6"].is_null());
        } else {
            assert_eq!(server["ipv6"], "2001:db8::2");
        }
    }
    assert!(c1.body["install_command"].is_null());

    // 9. Speedtest requires explicit traffic confirmation.
    let deny_st = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "POST",
        "/probe/api/servers/hk-01/tasks",
        Some(&json!({"task":"speedtest","preset":"small","confirm_traffic":false})),
    );
    assert_eq!(deny_st.status, 400);

    // 10. Revoking agent credential immediately stops accepting reports.
    let rev = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "POST",
        "/probe/api/servers/hk-01/revoke",
        Some(&json!({})),
    );
    assert_eq!(rev.status, 200);
    let (after_rev, _) = raw_http(
        &s.address,
        "GET",
        "/probe/agent/tasks",
        Some(&dev_tok1),
        None,
    );
    assert_eq!(after_rev, 401);

    // Verify cn-01 token still works (isolated revocation).
    let (cn_ok, _) = raw_http(
        &s.address,
        "GET",
        "/probe/agent/tasks",
        Some(&dev_tok2),
        None,
    );
    assert_eq!(cn_ok, 200);

    // 11. Main hub sync cursor must remain untouched by all probe activity!
    let after_seq = f.count("SELECT COALESCE(MAX(sequence),0) FROM sync_changes");
    assert_eq!(
        before_seq, after_seq,
        "probe telemetry must not enter main business sync_changes"
    );

    // 12. Verify probe backup CLI works cleanly.
    let probe_db = f.db.parent().unwrap().join("probe.sqlite3");
    let backup_file = f.directory.path().join("probe-backup.sqlite3");
    let restored_file = f.directory.path().join("probe-restored.sqlite3");
    let b_out = f.admin(&[
        "probe",
        "backup",
        probe_db.to_str().unwrap(),
        backup_file.to_str().unwrap(),
    ]);
    assert!(b_out.status.success(), "probe backup failed");
    let r_out = f.admin(&[
        "probe",
        "restore",
        backup_file.to_str().unwrap(),
        restored_file.to_str().unwrap(),
    ]);
    assert!(r_out.status.success(), "probe restore failed");
    assert!(restored_file.is_file());

    s.stop();
    stop_mock.store(true, std::sync::atomic::Ordering::Relaxed);
    stop_tcp.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = mock_thread.join();
    let _ = tcp_thread.join();
}

trait AddrExt {
    fn address_or<'a>(&self, fallback: &'a str) -> &'a str {
        fallback
    }
}
impl AddrExt for Fixture {}

#[test]
fn probe_real_agent_lifecycle_spool_restart_and_packaging() {
    let f = Fixture::new();
    let owner_hdr = f.add("probe-owner-2");
    let agent_bin = Path::new(BINARY).with_file_name("personal-hub-agent");
    assert!(
        agent_bin.is_file(),
        "personal-hub-agent must be built alongside personal-hub"
    );

    // Pick a fixed free port so we can stop and restart the server at the same address.
    let bind_addr = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().to_string()
    };

    let (mock_url, stop_mock, mock_thread) = spawn_mock_http(|path| {
        match path {
        "/chatgpt" => (200, "text/html", "<html>ChatGPT</html>".to_owned()),
        "/chatgpt/api" => (
            401,
            "application/json",
            r#"{"error":{"type":"invalid_request_error","message":"You didn't provide an API key."}}"#.to_owned(),
        ),
        "/chatgpt/trace" => (200, "text/plain", "fl=1\nloc=HK\n".to_owned()),
        "/claude" => (403, "text/html", "app-unavailable-in-region".to_owned()),
        "/google" => (
            200,
            "text/html",
            "Our systems have detected unusual traffic".to_owned(),
        ),
        "/youtube" => (200, "text/html", "<html>ok</html>".to_owned()),
        "/ipv4" => (200, "text/plain", "203.0.113.55\n".to_owned()),
        _ => (404, "text/plain", "missing".to_owned()),
    }
    });

    let start_server = |f: &Fixture, addr: &str| {
        let mut cmd = f.command();
        cmd.env("PERSONAL_HUB_BIND", addr)
            .env("PERSONAL_HUB_PROBE_DISABLE_AUTO", "1")
            .env("PERSONAL_HUB_PROBE_ALLOW_LOOPBACK_TEST", "1")
            .env("PERSONAL_HUB_AGENT_ORIGIN", "https://fixture.example.org")
            .env("PERSONAL_HUB_PROBE_SERVICE_MOCK_BASE", &mock_url)
            .env(
                "PERSONAL_HUB_PROBE_PUBLIC_IPV4_URL",
                format!("{mock_url}/ipv4"),
            );
        Server::start_command(f, cmd)
    };
    let mut s = start_server(&f, &bind_addr);

    // 1. Verify mock service checks run cleanly through local-hub manual task.
    let trigger_svc = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "POST",
        "/probe/api/servers/local-hub/tasks",
        Some(&json!({"task":"service_check","ip_version":4})),
    );
    assert_eq!(trigger_svc.status, 200);
    let mut svc_ready = false;
    for _ in 0..40 {
        let det = request(
            &f,
            &s.address,
            Some(&owner_hdr),
            "GET",
            "/probe/api/servers/local-hub",
            None,
        );
        let checks = det.body["service_checks"].as_array().unwrap();
        if checks.iter().any(|c| {
            c["service_id"] == "chatgpt" && c["status"] == "available" && c["region"].is_null()
        }) && checks
            .iter()
            .any(|c| c["service_id"] == "claude" && c["status"] == "region_blocked")
            && checks
                .iter()
                .any(|c| c["service_id"] == "google" && c["status"] == "partial")
            && checks
                .iter()
                .any(|c| c["service_id"] == "youtube" && c["status"] == "uncertain")
        {
            svc_ready = true;
            break;
        }
        thread::sleep(Duration::from_millis(150));
    }
    assert!(
        svc_ready,
        "service checks must classify available/region_blocked/partial/uncertain accurately"
    );

    // 2. Create remote server & register real personal-hub-agent binary via --token-file.
    let created = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "POST",
        "/probe/api/servers",
        Some(&json!({"id":"edge-01","name":"边缘 01","region_code":"JP"})),
    );
    assert_eq!(created.status, 201);
    let enroll_tok = created.body["enrollment_token"].as_str().unwrap();
    let reg_cmd = created.body["install_command"].as_str().unwrap();
    assert!(reg_cmd.contains("https://fixture.example.org"));
    assert!(
        !reg_cmd.contains(enroll_tok) && !reg_cmd.contains("phubr_") && !reg_cmd.contains("phubp."),
        "generated install commands must never embed plaintext enrollment token"
    );
    assert!(reg_cmd.contains("phubi_") && reg_cmd.contains("--token-stdin"));
    assert!(
        include_str!("../../scripts/install-agent.sh").contains("runuser -u personal-hub-agent")
    );
    let path = format!(
        "/probe/api/servers/local-hub/tasks/{}",
        trigger_svc.body["task_id"].as_str().unwrap()
    );
    let done = request(&f, &s.address, Some(&owner_hdr), "GET", &path, None);
    assert_eq!(done.body["state"], "completed");
    assert!(
        !done.body["result"]["service_checks"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        request(
            &f,
            &s.address,
            Some(&owner_hdr),
            "GET",
            &path.replace("local-hub", "edge-01"),
            None
        )
        .status,
        404
    );
    assert_eq!(
        request(&f, &s.address, None, "GET", &path, None).status,
        401
    );
    assert_eq!(
        request(
            &f,
            &s.address,
            Some(&owner_hdr),
            "POST",
            "/probe/api/servers/edge-01/tasks",
            Some(&json!({"task":"service_check","service_id":"copilot"}))
        )
        .status,
        400
    );

    // Update collection interval to minimum allowed (30s) via settings API.
    let settings = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "GET",
        "/probe/api/settings",
        None,
    );
    let mut cfg = settings.body["config"].clone();
    assert_eq!(settings.body["services"].as_array().unwrap().len(), 16);
    cfg["enabled_services"]
        .as_array_mut()
        .unwrap()
        .push(json!("copilot"));
    cfg["intervals"]["resource_interval_secs"] = json!(30);
    let put_cfg = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "PUT",
        "/probe/api/settings",
        Some(&cfg),
    );
    assert_eq!(put_cfg.status, 200);

    let tok_file = f.directory.path().join("enroll.tok");
    let mut tf = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tok_file)
        .unwrap();
    tf.write_all(enroll_tok.as_bytes()).unwrap();
    drop(tf);

    let agent_prefix = f.directory.path().join("agent-prefix");
    let pkg_out = f.directory.path().join("personal-hub-agent-test-v1.tar.gz");
    let pkg_cmd = Command::new("bash")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/package-agent-release.sh"))
        .args([
            "--binary",
            agent_bin.to_str().unwrap(),
            "--version",
            "test-v1",
            "--output",
            pkg_out.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        pkg_cmd.status.success(),
        "package-agent-release failed: {}",
        String::from_utf8_lossy(&pkg_cmd.stderr)
    );

    // Verify package internal SHA256SUMS.
    let unpack = f.directory.path().join("agent-unpack");
    fs::create_dir(&unpack).unwrap();
    assert!(
        Command::new("tar")
            .args([
                "-xzf",
                pkg_out.to_str().unwrap(),
                "-C",
                unpack.to_str().unwrap()
            ])
            .status()
            .unwrap()
            .success()
    );
    let pkg_dir = unpack.join("personal-hub-agent-test-v1");
    assert!(
        Command::new("sha256sum")
            .current_dir(&pkg_dir)
            .args(["--check", "SHA256SUMS"])
            .status()
            .unwrap()
            .success()
    );

    // Execute the generated command unchanged. The fixture substitutes local
    // release downloads and maps systemd deployment to the real prefix installer.
    if rustix::process::geteuid().is_root() {
        use std::io::Write;
        let create = request(
            &f,
            &s.address,
            Some(&owner_hdr),
            "POST",
            "/probe/api/servers",
            Some(&json!({"id":"quick","name":"one paste"})),
        );
        let renew = || {
            request(
                &f,
                &s.address,
                Some(&owner_hdr),
                "POST",
                "/probe/api/servers/quick/enrollment",
                Some(&json!({})),
            )
            .body
        };
        let run = |body: &serde_json::Value, mode: &str| {
            let command = body["install_command"]
                .as_str()
                .expect("missing generated command");
            assert!(!command.contains(body["enrollment_token"].as_str().unwrap()));
            let mut child = Command::new("bash")
                .arg(
                    Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("tests/device_sync/probe-install.sh"),
                )
                .args([pkg_out.to_str().unwrap(), &bind_addr, mode])
                .stdin(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(command.as_bytes())
                .unwrap();
            assert!(child.wait().unwrap().success(), "install case {mode}");
        };
        run(&create.body, "bad-checksum");
        run(&create.body, "bad-internal");
        run(&create.body, "wrong-server");
        let expired = renew();
        run(&create.body, "superseded");
        let db = Connection::open(f.db.parent().unwrap().join("probe.sqlite3")).unwrap();
        db.execute(
            "UPDATE servers SET install_expires_at=0 WHERE id='quick'",
            [],
        )
        .unwrap();
        run(&expired, "expired");
        let revoked = renew();
        request(
            &f,
            &s.address,
            Some(&owner_hdr),
            "POST",
            "/probe/api/servers/quick/revoke",
            Some(&json!({})),
        );
        run(&revoked, "revoked");
        let valid = renew();
        run(&valid, "first");
        run(&valid, "repeat");
        run(&valid, "replay");
        assert_eq!(raw_http(&s.address,"POST","/probe/agent/register",None,Some(&json!({
            "server_id":"quick","agent_version":"test","enrollment_token":valid["enrollment_token"]
        }))).0,401);
    }

    // Install via install-agent.sh --prefix (registers using --token-file).
    let inst = Command::new("bash")
        .arg(pkg_dir.join("scripts/install-agent.sh"))
        .args([
            "--prefix",
            agent_prefix.to_str().unwrap(),
            "--server",
            &format!("http://{bind_addr}"),
            "--server-id",
            "edge-01",
            "--token-file",
            tok_file.to_str().unwrap(),
        ])
        .env("PERSONAL_HUB_AGENT_ALLOW_INSECURE_LOOPBACK", "1")
        .output()
        .unwrap();
    assert!(
        inst.status.success(),
        "install-agent --prefix failed: {}",
        String::from_utf8_lossy(&inst.stderr)
    );
    let agent_cfg_path = agent_prefix.join("config/agent.json");
    let agent_spool_path = agent_prefix.join("state/spool.json");
    let installed_agent_bin = agent_prefix.join("bin/personal-hub-agent");
    let original_cfg_bytes = fs::read(&agent_cfg_path).unwrap();

    // 3. Run real agent daemon; wait for initial metrics & static info report.
    let spawn_agent = || {
        Command::new(&installed_agent_bin)
            .args([
                "run",
                "--config",
                agent_cfg_path.to_str().unwrap(),
                "--spool",
                agent_spool_path.to_str().unwrap(),
            ])
            .env("PERSONAL_HUB_AGENT_ALLOW_INSECURE_LOOPBACK", "1")
            .env("PERSONAL_HUB_PROBE_DISABLE_AUTO", "1")
            .env("PERSONAL_HUB_AGENT_POLL_SECS", "1")
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let mut agent = spawn_agent();
    let mut edge_seen = false;
    for _ in 0..50 {
        let ov = request(
            &f,
            &s.address,
            Some(&owner_hdr),
            "GET",
            "/probe/api/overview",
            None,
        );
        if ov.body["servers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["id"] == "edge-01" && x["metrics"].is_object())
        {
            edge_seen = true;
            break;
        }
        thread::sleep(Duration::from_millis(150));
    }
    assert!(
        edge_seen,
        "real personal-hub-agent must report metrics to server"
    );

    // 4. Stop server while agent runs -> trigger agent restart with spool preservation.
    s.stop();
    let _ = Command::new("kill")
        .args(["-INT", &agent.id().to_string()])
        .status();
    let _ = agent.wait();
    // Seed a synthetic spooled report so we verify offline spool drain on reconnect deterministically.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let spooled = json!([{
        "report_id": "offline-spooled-1",
        "ts": now - 5,
        "boot_id": "boot-offline",
        "metrics": {
            "cpu_pct": 12.5, "cpu_steal_pct": 0.0, "load1": 0.1, "load5": 0.1, "load15": 0.1,
            "mem_total_bytes": 1073741824u64, "mem_avail_bytes": 536870912u64, "mem_used_bytes": 536870912u64, "mem_used_pct": 50.0,
            "swap_total_bytes": 0u64, "swap_free_bytes": 0u64, "swap_used_bytes": 0u64, "swap_used_pct": 0.0,
            "uptime_secs": 120u64,
            "nics": [{"name":"eth0","rx_bytes":8192,"tx_bytes":4096}],
            "net_rx_bytes_total": 8192, "net_tx_bytes_total": 4096
        }
    }]);
    fs::write(&agent_spool_path, serde_json::to_vec(&spooled).unwrap()).unwrap();

    // 5. Upgrade agent via upgrade-agent.sh --prefix and verify config & spool preserved!
    let up = Command::new("bash")
        .arg(pkg_dir.join("scripts/upgrade-agent.sh"))
        .args([
            "--prefix",
            agent_prefix.to_str().unwrap(),
            "--binary",
            agent_bin.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        up.status.success(),
        "upgrade-agent --prefix failed: {}",
        String::from_utf8_lossy(&up.stderr)
    );
    assert_eq!(
        fs::read(&agent_cfg_path).unwrap(),
        original_cfg_bytes,
        "agent upgrade must preserve agent.json"
    );
    assert!(
        agent_spool_path.is_file(),
        "agent upgrade must preserve spool.json"
    );

    // 6. Restart server and agent; verify spooled report is drained and recorded.
    let mut s = start_server(&f, &bind_addr);
    let mut agent = spawn_agent();
    let mut drained = false;
    for _ in 0..50 {
        let probe_conn = Connection::open(f.db.parent().unwrap().join("probe.sqlite3")).unwrap();
        let found: i64 = probe_conn
            .query_row(
                "SELECT COUNT(*) FROM agent_reports_dedup WHERE server_id='edge-01' AND report_id='offline-spooled-1'",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if found == 1 {
            drained = true;
            break;
        }
        thread::sleep(Duration::from_millis(150));
    }
    let _ = Command::new("kill")
        .args(["-INT", &agent.id().to_string()])
        .status();
    let _ = agent.wait();
    assert!(
        drained,
        "restarted upgraded agent must deliver spooled offline reports"
    );

    // 7. Verify main hub install.sh --upgrade backs up probe.sqlite3 and preserves data.
    s.stop();
    let hub_prefix = f.directory.path().join("hub-upgrade-prefix");
    let inst1 = Command::new("bash")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/install.sh"))
        .args([
            "--prefix",
            hub_prefix.to_str().unwrap(),
            "--binary",
            BINARY,
            "--version",
            "probe-u1",
        ])
        .output()
        .unwrap();
    assert!(inst1.status.success(), "hub fresh install failed");
    fs::copy(
        f.db.parent().unwrap().join("probe.sqlite3"),
        hub_prefix.join("data/probe.sqlite3"),
    )
    .unwrap();
    let inst2 = Command::new("bash")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/install.sh"))
        .args([
            "--prefix",
            hub_prefix.to_str().unwrap(),
            "--binary",
            BINARY,
            "--version",
            "probe-u2",
            "--upgrade",
        ])
        .output()
        .unwrap();
    assert!(
        inst2.status.success(),
        "hub upgrade failed: {}",
        String::from_utf8_lossy(&inst2.stderr)
    );
    let has_probe_backup = fs::read_dir(hub_prefix.join("backups"))
        .unwrap()
        .filter_map(Result::ok)
        .any(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("pre-upgrade-probe-")
        });
    assert!(
        has_probe_backup,
        "main server upgrade must create pre-upgrade-probe-*.sqlite3 backup"
    );
    let after_conn = Connection::open(hub_prefix.join("data/probe.sqlite3")).unwrap();
    let preserved: i64 = after_conn
        .query_row("SELECT COUNT(*) FROM servers WHERE id='edge-01'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(
        preserved, 1,
        "probe server record must survive main server upgrade"
    );

    stop_mock.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = mock_thread.join();
}

#[test]
fn probe_non_root_agent_systemd_permissions_and_preflight() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt, chown};
    let euid = rustix::process::geteuid().as_raw();
    assert_eq!(
        euid, 0,
        "expected root test environment to validate runuser -u nobody"
    );
    let agent_bin = Path::new(BINARY).with_file_name("personal-hub-agent");
    assert!(agent_bin.is_file());

    let f = Fixture::new();
    let owner_hdr = f.add("perm-owner");
    let mut cmd = f.command();
    cmd.env("PERSONAL_HUB_PROBE_DISABLE_AUTO", "1")
        .env("PERSONAL_HUB_PROBE_ALLOW_LOOPBACK_TEST", "1");
    let mut s = Server::start_command(&f, cmd);

    let created = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "POST",
        "/probe/api/servers",
        Some(&json!({"id":"perm-01","name":"权限验收 01"})),
    );
    assert_eq!(created.status, 201);
    let tok = created.body["enrollment_token"]
        .as_str()
        .unwrap()
        .to_owned();

    // Mirror /etc and /var/lib layout on Debian 13.
    let sandbox_root = f.directory.path().join("systemd-equiv");
    fs::create_dir(&sandbox_root).unwrap();
    fs::set_permissions(&sandbox_root, fs::Permissions::from_mode(0o755)).unwrap();
    let etc_dir = sandbox_root.join("etc-personal-hub-agent");
    let state_dir = sandbox_root.join("var-lib-personal-hub-agent");
    fs::create_dir(&etc_dir).unwrap();
    fs::create_dir(&state_dir).unwrap();

    // Copy executable to world-executable path so nobody can invoke it without touching target/.
    let bin_copy = sandbox_root.join("personal-hub-agent");
    fs::copy(&agent_bin, &bin_copy).unwrap();
    fs::set_permissions(&bin_copy, fs::Permissions::from_mode(0o755)).unwrap();

    // Write root-owned 0600 token file (piped onto stdin by root, never directly readable by nobody).
    let tok_file = sandbox_root.join("enroll.tok");
    let mut tf = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tok_file)
        .unwrap();
    tf.write_all(tok.as_bytes()).unwrap();
    drop(tf);

    let cfg_path = etc_dir.join("agent.json");
    let spool_path = state_dir.join("spool.json");
    let server_url = format!("http://{}", s.address);
    let euid = rustix::process::geteuid().as_raw();

    if euid == 0 {
        match chown(&etc_dir, Some(0), Some(65534)) {
            Ok(()) => {
                use std::os::unix::process::CommandExt;
                let mut parent_tmp = sandbox_root.parent().unwrap().to_path_buf();
                let mut restored_parents = Vec::new();
                while parent_tmp.as_os_str() != "/" {
                    let mode = fs::metadata(&parent_tmp).unwrap().mode() & 0o777;
                    if mode & 0o001 == 0 {
                        let _ = fs::set_permissions(
                            &parent_tmp,
                            fs::Permissions::from_mode(mode | 0o001),
                        );
                        restored_parents.push((parent_tmp.clone(), mode));
                    }
                    if parent_tmp == Path::new("/tmp") {
                        break;
                    }
                    let Some(p) = parent_tmp.parent() else {
                        break;
                    };
                    parent_tmp = p.to_path_buf();
                }

                // 1. Reproduce original broken permission (root:65534 0750):
                // must fail preflight AND must NOT consume the one-time enrollment token.
                fs::set_permissions(&etc_dir, fs::Permissions::from_mode(0o750)).unwrap();
                chown(&state_dir, Some(65534), Some(65534)).unwrap();
                fs::set_permissions(&state_dir, fs::Permissions::from_mode(0o700)).unwrap();

                let stdin_bad = File::open(&tok_file).unwrap();
                let bad = Command::new("runuser")
                    .args(["-u", "nobody", "--"])
                    .arg(&bin_copy)
                    .args([
                        "register",
                        "--server",
                        &server_url,
                        "--server-id",
                        "perm-01",
                        "--config",
                        cfg_path.to_str().unwrap(),
                        "--spool",
                        spool_path.to_str().unwrap(),
                        "--token-stdin",
                    ])
                    .env("PERSONAL_HUB_AGENT_ALLOW_INSECURE_LOOPBACK", "1")
                    .stdin(Stdio::from(stdin_bad))
                    .output()
                    .unwrap();
                assert!(
                    !bad.status.success(),
                    "root:nobody 0750 must fail preflight"
                );
                let bad_err = String::from_utf8_lossy(&bad.stderr);
                assert!(
                    bad_err.contains("cannot create temp config file"),
                    "unexpected preflight error: {bad_err}"
                );
                assert!(!cfg_path.exists());

                // 2. Fix ownership to nobody:nobody 0700 (exact fixed install-agent.sh layout):
                // the SAME unconsumed enrollment token must now succeed!
                chown(&etc_dir, Some(65534), Some(65534)).unwrap();
                fs::set_permissions(&etc_dir, fs::Permissions::from_mode(0o700)).unwrap();
                let stdin_ok = File::open(&tok_file).unwrap();
                let ok = Command::new("runuser")
                    .args(["-u", "nobody", "--"])
                    .arg(&bin_copy)
                    .args([
                        "register",
                        "--server",
                        &server_url,
                        "--server-id",
                        "perm-01",
                        "--config",
                        cfg_path.to_str().unwrap(),
                        "--spool",
                        spool_path.to_str().unwrap(),
                        "--token-stdin",
                    ])
                    .env("PERSONAL_HUB_AGENT_ALLOW_INSECURE_LOOPBACK", "1")
                    .stdin(Stdio::from(stdin_ok))
                    .output()
                    .unwrap();
                assert!(
                    ok.status.success(),
                    "non-root register must succeed with 0700 service-user dir: {}",
                    String::from_utf8_lossy(&ok.stderr)
                );
                let meta = fs::metadata(&cfg_path).unwrap();
                assert_eq!(meta.uid(), 65534);
                assert_eq!(meta.mode() & 0o777, 0o600);

                // Token is now consumed (second attempt rejected with 401).
                let (reuse, _) = raw_http(
                    &s.address,
                    "POST",
                    "/probe/agent/register",
                    None,
                    Some(
                        &json!({"server_id":"perm-01","enrollment_token":tok,"agent_version":"0.1.0"}),
                    ),
                );
                assert_eq!(reuse, 401);

                // 3. Tighten config dir to 0500 (simulating ProtectSystem=strict read-only /etc):
                // drop uid/gid directly (mirroring systemd User=/Group=) so SIGINT hits agent directly.
                fs::set_permissions(&etc_dir, fs::Permissions::from_mode(0o500)).unwrap();
                let mut agent = Command::new(&bin_copy)
                    .args([
                        "run",
                        "--config",
                        cfg_path.to_str().unwrap(),
                        "--spool",
                        spool_path.to_str().unwrap(),
                    ])
                    .uid(65534)
                    .gid(65534)
                    .env("PERSONAL_HUB_AGENT_ALLOW_INSECURE_LOOPBACK", "1")
                    .env("PERSONAL_HUB_PROBE_DISABLE_AUTO", "1")
                    .env("PERSONAL_HUB_AGENT_POLL_SECS", "1")
                    .stdout(Stdio::null())
                    .stderr(Stdio::piped())
                    .spawn()
                    .unwrap();

                let mut reported = false;
                for _ in 0..40 {
                    let ov = request(
                        &f,
                        &s.address,
                        Some(&owner_hdr),
                        "GET",
                        "/probe/api/overview",
                        None,
                    );
                    if ov.body["servers"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|x| x["id"] == "perm-01" && x["metrics"].is_object())
                    {
                        reported = true;
                        break;
                    }
                    thread::sleep(Duration::from_millis(150));
                }
                let _ = Command::new("kill")
                    .args(["-INT", &agent.id().to_string()])
                    .status();
                let _ = agent.wait();
                let _ = fs::set_permissions(&etc_dir, fs::Permissions::from_mode(0o700));
                for (p, mode) in restored_parents {
                    let _ = fs::set_permissions(p, fs::Permissions::from_mode(mode));
                }
                s.stop();
                assert!(
                    reported,
                    "non-root agent under read-only 0500 config dir must report metrics"
                );
                println!(
                    "verified real non-root nobody (uid 65534) systemd-equivalent permissions"
                );
            }
            Err(err) if matches!(err.raw_os_error(), Some(22) | Some(1)) => {
                // Single-uid sandbox user namespace where uid 65534 is unmapped:
                // verify preflight fails cleanly without consuming the enrollment token.
                let bad_target = etc_dir.join("agent-as-dir");
                fs::create_dir(&bad_target).unwrap();
                let stdin_bad = File::open(&tok_file).unwrap();
                let bad = Command::new(&bin_copy)
                    .args([
                        "register",
                        "--server",
                        &server_url,
                        "--server-id",
                        "perm-01",
                        "--config",
                        bad_target.to_str().unwrap(),
                        "--token-stdin",
                    ])
                    .env("PERSONAL_HUB_AGENT_ALLOW_INSECURE_LOOPBACK", "1")
                    .stdin(Stdio::from(stdin_bad))
                    .output()
                    .unwrap();
                assert!(!bad.status.success());
                let (ok_after, _) = raw_http(
                    &s.address,
                    "POST",
                    "/probe/agent/register",
                    None,
                    Some(
                        &json!({"server_id":"perm-01","enrollment_token":tok,"agent_version":"0.1.0"}),
                    ),
                );
                assert_eq!(ok_after, 200, "preflight failure must not consume token");
                s.stop();
            }
            Err(err) => panic!("unexpected chown error: {err}"),
        }
    } else {
        fs::set_permissions(&etc_dir, fs::Permissions::from_mode(0o500)).unwrap();
        let stdin_bad = File::open(&tok_file).unwrap();
        let bad = Command::new(&bin_copy)
            .args([
                "register",
                "--server",
                &server_url,
                "--server-id",
                "perm-01",
                "--config",
                cfg_path.to_str().unwrap(),
                "--spool",
                spool_path.to_str().unwrap(),
                "--token-stdin",
            ])
            .env("PERSONAL_HUB_AGENT_ALLOW_INSECURE_LOOPBACK", "1")
            .stdin(Stdio::from(stdin_bad))
            .output()
            .unwrap();
        assert!(!bad.status.success());
        assert!(String::from_utf8_lossy(&bad.stderr).contains("cannot create temp config file"));

        fs::set_permissions(&etc_dir, fs::Permissions::from_mode(0o700)).unwrap();
        let stdin_ok = File::open(&tok_file).unwrap();
        let ok = Command::new(&bin_copy)
            .args([
                "register",
                "--server",
                &server_url,
                "--server-id",
                "perm-01",
                "--config",
                cfg_path.to_str().unwrap(),
                "--spool",
                spool_path.to_str().unwrap(),
                "--token-stdin",
            ])
            .env("PERSONAL_HUB_AGENT_ALLOW_INSECURE_LOOPBACK", "1")
            .stdin(Stdio::from(stdin_ok))
            .output()
            .unwrap();
        assert!(ok.status.success());
        assert_eq!(fs::metadata(&cfg_path).unwrap().mode() & 0o777, 0o600);
        s.stop();
    }
}

#[test]
fn probe_intervals_traffic_heartbeat_speedtest_and_cancellation() {
    let f = Fixture::new();
    let owner_hdr = f.add("life-owner");
    let bind_addr = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().to_string()
    };
    let start_srv = |f: &Fixture, addr: &str| {
        let mut cmd = f.command();
        cmd.env("PERSONAL_HUB_BIND", addr)
            .env("PERSONAL_HUB_PROBE_DISABLE_AUTO", "1")
            .env("PERSONAL_HUB_PROBE_ALLOW_LOOPBACK_TEST", "1");
        Server::start_command(f, cmd)
    };
    let mut s = start_srv(&f, &bind_addr);

    let c = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "POST",
        "/probe/api/servers",
        Some(&json!({"id":"node-1","name":"节点 1"})),
    );
    let tok = c.body["enrollment_token"].as_str().unwrap().to_owned();
    let (_, rbody) = raw_http(
        &s.address,
        "POST",
        "/probe/agent/register",
        None,
        Some(&json!({"server_id":"node-1","enrollment_token":tok,"agent_version":"0.1.0"})),
    );
    let dev_tok = rbody["device_token"].as_str().unwrap().to_owned();

    // 1. traffic_sample-only reports update traffic_daily without inserting metrics_raw.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let t_batch = json!({
        "server_id": "node-1",
        "agent_version": "0.1.0",
        "items": [
            {"report_id":"ts1","ts":now-120,"boot_id":"b1","traffic_sample":{"nics":[{"name":"eth0","rx_bytes":100,"tx_bytes":50}],"net_rx_bytes_total":100,"net_tx_bytes_total":50}},
            {"report_id":"ts2","ts":now-60,"boot_id":"b1","traffic_sample":{"nics":[{"name":"eth0","rx_bytes":400,"tx_bytes":200}],"net_rx_bytes_total":400,"net_tx_bytes_total":200}}
        ]
    });
    let (st_ts, _) = raw_http(
        &s.address,
        "POST",
        "/probe/agent/report?config_version=1",
        Some(&dev_tok),
        Some(&t_batch),
    );
    assert_eq!(st_ts, 200);
    let pconn = Connection::open(f.db.parent().unwrap().join("probe.sqlite3")).unwrap();
    let mraw_cnt: i64 = pconn
        .query_row(
            "SELECT COUNT(*) FROM metrics_raw WHERE server_id='node-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        mraw_cnt, 0,
        "traffic_sample must not fabricate metrics_raw rows"
    );
    let det = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "GET",
        "/probe/api/servers/node-1",
        None,
    );
    assert_eq!(det.body["traffic"]["cycle"]["rx_bytes"], 300);
    assert_eq!(det.body["traffic"]["cycle"]["tx_bytes"], 150);

    // 1b. disk_sample-only reports update latest_disk and overview disk specs without fabricating metrics_raw.
    let d_batch = json!({
        "server_id": "node-1",
        "agent_version": "0.1.0",
        "items": [{
            "report_id": "ds1",
            "ts": now - 50,
            "boot_id": "b1",
            "disk_sample": {
                "disk_total_bytes": 42949672960u64,
                "disk_used_bytes": 10737418240u64,
                "disk_avail_bytes": 32212254720u64,
                "disk_used_pct": 25.0,
                "disks": [{
                    "mount": "/", "device": "/dev/vda1", "fs_type": "ext4",
                    "total_bytes": 42949672960u64, "used_bytes": 10737418240u64,
                    "avail_bytes": 32212254720u64, "usage_pct": 25.0
                }]
            }
        }]
    });
    let (st_ds, _) = raw_http(
        &s.address,
        "POST",
        "/probe/agent/report?config_version=1",
        Some(&dev_tok),
        Some(&d_batch),
    );
    assert_eq!(st_ds, 200);
    let mraw_cnt_after_ds: i64 = pconn
        .query_row(
            "SELECT COUNT(*) FROM metrics_raw WHERE server_id='node-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        mraw_cnt_after_ds, 0,
        "disk_sample must not fabricate metrics_raw rows"
    );
    let det_ds = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "GET",
        "/probe/api/servers/node-1",
        None,
    );
    assert_eq!(det_ds.body["latest_disk"]["disk_used_pct"], 25.0);
    let ov_ds = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "GET",
        "/probe/api/overview",
        None,
    );
    let n1_card = ov_ds.body["servers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == "node-1")
        .unwrap();
    assert_eq!(n1_card["specs"]["disk_total_bytes"], 42949672960u64);
    assert_eq!(n1_card["latest_disk"]["disk_used_pct"], 25.0);

    // After a metrics row exists (without disk fields), a subsequent disk_sample updates both
    // latest_disk and latest_metrics disk fields without inserting another metrics_raw row.
    let m_no_disk = json!({
        "server_id": "node-1",
        "agent_version": "0.1.0",
        "items": [{
            "report_id": "md1",
            "ts": now - 40,
            "boot_id": "b1",
            "metrics": {
                "cpu_pct": 15.0, "cpu_steal_pct": 0.0, "load1": 0.1, "load5": 0.1, "load15": 0.1,
                "mem_total_bytes": 1073741824u64, "mem_avail_bytes": 536870912u64,
                "mem_used_bytes": 536870912u64, "mem_used_pct": 50.0,
                "swap_total_bytes": 0u64, "swap_free_bytes": 0u64,
                "swap_used_bytes": 0u64, "swap_used_pct": 0.0,
                "uptime_secs": 200u64, "nics": [], "net_rx_bytes_total": 0u64, "net_tx_bytes_total": 0u64
            }
        }]
    });
    assert_eq!(
        raw_http(
            &s.address,
            "POST",
            "/probe/agent/report?config_version=1",
            Some(&dev_tok),
            Some(&m_no_disk)
        )
        .0,
        200
    );
    let d_batch2 = json!({
        "server_id": "node-1",
        "agent_version": "0.1.0",
        "items": [{
            "report_id": "ds2",
            "ts": now - 30,
            "boot_id": "b1",
            "disk_sample": {
                "disk_total_bytes": 42949672960u64,
                "disk_used_bytes": 21474836480u64,
                "disk_avail_bytes": 21474836480u64,
                "disk_used_pct": 50.0,
                "disks": []
            }
        }]
    });
    assert_eq!(
        raw_http(
            &s.address,
            "POST",
            "/probe/agent/report?config_version=1",
            Some(&dev_tok),
            Some(&d_batch2)
        )
        .0,
        200
    );
    let mraw_cnt_final: i64 = pconn
        .query_row(
            "SELECT COUNT(*) FROM metrics_raw WHERE server_id='node-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(mraw_cnt_final, 1);
    let det_ds2 = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "GET",
        "/probe/api/servers/node-1",
        None,
    );
    assert_eq!(det_ds2.body["latest_disk"]["disk_used_pct"], 50.0);
    assert_eq!(det_ds2.body["latest_metrics"]["disk_used_pct"], 50.0);

    // 2. Heartbeat poll independently updates last_seen_at.
    pconn
        .execute(
            "UPDATE servers SET last_seen_at=?1 WHERE id='node-1'",
            [now - 600],
        )
        .unwrap();
    let (hb_st, _) = raw_http(
        &s.address,
        "GET",
        "/probe/agent/tasks?config_version=1&heartbeat=1",
        Some(&dev_tok),
        None,
    );
    assert_eq!(hb_st, 200);
    let seen_after: i64 = pconn
        .query_row(
            "SELECT last_seen_at FROM servers WHERE id='node-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        seen_after >= now - 2,
        "heartbeat=1 must refresh last_seen_at"
    );

    // 3. Parallel speedtest on same server rejected with 409 Conflict.
    let st1 = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "POST",
        "/probe/api/servers/node-1/tasks",
        Some(&json!({"task":"speedtest","preset":"small","confirm_traffic":true})),
    );
    assert_eq!(st1.status, 200);
    let tid1 = st1.body["task_id"].as_str().unwrap().to_owned();
    let st2 = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "POST",
        "/probe/api/servers/node-1/tasks",
        Some(&json!({"task":"speedtest","preset":"small","confirm_traffic":true})),
    );
    assert_eq!(st2.status, 409);
    assert_eq!(st2.body["error"], "speedtest_already_running");

    // 4. Cancelled task cannot be overwritten by a late Completed report.
    let can = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "POST",
        &format!("/probe/api/servers/node-1/tasks/{tid1}/cancel"),
        Some(&json!({})),
    );
    assert_eq!(can.status, 200);
    let late = json!({
        "server_id": "node-1",
        "agent_version": "0.1.0",
        "items": [{
            "report_id": "late-st",
            "ts": now,
            "boot_id": "b1",
            "speedtest_result": {
                "task_id": tid1, "preset": "small", "status": "completed",
                "download_mbps": 100.0, "upload_mbps": 50.0,
                "bytes_downloaded": 1000, "bytes_uploaded": 500,
                "duration_ms": 100, "provider": "cloudflare"
            },
            "task_update": {"task_id": tid1, "state": "completed"}
        }]
    });
    let (ls, _) = raw_http(
        &s.address,
        "POST",
        "/probe/agent/report?config_version=1",
        Some(&dev_tok),
        Some(&late),
    );
    assert_eq!(ls, 200);
    let t_state: String = pconn
        .query_row(
            "SELECT state FROM probe_tasks WHERE task_id=?1",
            [&tid1],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(t_state, "cancelled");
    let sr_status: String = pconn
        .query_row(
            "SELECT status FROM speedtest_runs WHERE task_id=?1",
            [&tid1],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(sr_status, "cancelled");

    // 5. Enqueue a new speedtest + dispatch a non-speedtest task, then restart main server:
    // both must be marked failed on startup instead of sticking in dispatched or replaying.
    let st3 = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "POST",
        "/probe/api/servers/node-1/tasks",
        Some(&json!({"task":"speedtest","preset":"small","confirm_traffic":true})),
    );
    assert_eq!(st3.status, 200);
    let tid3 = st3.body["task_id"].as_str().unwrap().to_owned();
    let cm = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "POST",
        "/probe/api/servers/node-1/tasks",
        Some(&json!({"task":"collect_metrics"})),
    );
    let tid_cm = cm.body["task_id"].as_str().unwrap().to_owned();
    pconn
        .execute(
            "UPDATE probe_tasks SET state='dispatched' WHERE task_id=?1",
            [&tid_cm],
        )
        .unwrap();
    s.stop();

    let mut s2 = start_srv(&f, &bind_addr);
    let st3_state: String = pconn
        .query_row(
            "SELECT state FROM probe_tasks WHERE task_id=?1",
            [&tid3],
            |r| r.get(0),
        )
        .unwrap();
    let cm_state: String = pconn
        .query_row(
            "SELECT state FROM probe_tasks WHERE task_id=?1",
            [&tid_cm],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(st3_state, "failed");
    assert_eq!(cm_state, "failed");
    let (poll_st, poll_body) = raw_http(
        &s2.address,
        "GET",
        "/probe/agent/tasks?config_version=1",
        Some(&dev_tok),
        None,
    );
    assert_eq!(poll_st, 200);
    assert!(poll_body["pending_tasks"].as_array().unwrap().is_empty());
    s2.stop();
}

#[test]
fn probe_fault_isolation_preserves_five_business_modules() {
    // Case A: Corrupt probe.sqlite3 must NOT prevent Personal Hub or 5 business modules from starting.
    let f = Fixture::new();
    let owner_hdr = f.add("fault-owner");
    let probe_db = f.db.parent().unwrap().join("probe.sqlite3");
    fs::write(&probe_db, b"not-a-valid-sqlite-database").unwrap();

    let mut cmd = f.command();
    cmd.env("PERSONAL_HUB_PROBE_DISABLE_AUTO", "1");
    let mut s = Server::start_command(&f, cmd);
    assert_eq!(
        request(&f, &s.address, None, "GET", "/health", None).status,
        200
    );
    assert_eq!(
        request(&f, &s.address, Some(&owner_hdr), "GET", "/todos", None).status,
        200
    );
    let pv = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "GET",
        "/probe/api/overview",
        None,
    );
    assert_eq!(pv.status, 503);
    assert_eq!(pv.body["error"], "probe_db_unavailable");
    let fake_dev_tok = format!("phubp.edge-01.{}", "a".repeat(64));
    let (ag_st, ag_body) = raw_http(
        &s.address,
        "GET",
        "/probe/agent/tasks",
        Some(&fake_dev_tok),
        None,
    );
    assert_eq!(ag_st, 503);
    assert_eq!(ag_body["error"], "probe_db_unavailable");
    s.stop();

    // Case B: Corrupt/insecure .probe.key with valid probe.sqlite3 keeps probe readable & degrades keys cleanly.
    let _ = fs::remove_file(&probe_db);
    let probe_key = f.db.parent().unwrap().join(".probe.key");
    fs::write(&probe_key, b"short-bad-key").unwrap();
    fs::set_permissions(&probe_key, fs::Permissions::from_mode(0o644)).unwrap();

    let mut cmd2 = f.command();
    cmd2.env("PERSONAL_HUB_PROBE_DISABLE_AUTO", "1");
    let mut s2 = Server::start_command(&f, cmd2);
    assert_eq!(
        request(&f, &s2.address, None, "GET", "/health", None).status,
        200
    );
    let ov = request(
        &f,
        &s2.address,
        Some(&owner_hdr),
        "GET",
        "/probe/api/overview",
        None,
    );
    assert_eq!(ov.status, 200);
    assert_eq!(ov.body["health"]["key_ok"], false);
    assert_eq!(ov.body["health"]["key_error"], "probe_key_unavailable");
    let put_k = request(
        &f,
        &s2.address,
        Some(&owner_hdr),
        "PUT",
        "/probe/api/api-keys",
        Some(&json!({"provider":"abuseipdb","api_key":"test-key-123456"})),
    );
    assert_eq!(put_k.status, 503);
    assert_eq!(put_k.body["error"], "probe_key_unavailable");
    s2.stop();
}

#[test]
fn probe_agent_retains_spool_on_invalid_or_zero_ack_with_backoff() {
    use std::collections::HashSet;
    use std::io::Read;
    use std::sync::{Arc, Mutex};

    let f = Fixture::new();
    let agent_bin = Path::new(BINARY).with_file_name("personal-hub-agent");
    assert!(agent_bin.is_file(), "personal-hub-agent must be built");

    let cfg_path = f.directory.path().join("ack-agent.json");
    let spool_path = f.directory.path().join("ack-spool.json");

    // Local mock server capturing every POST /probe/agent/report attempt with timestamp & report_ids.
    #[derive(Default)]
    struct MockLog {
        reports: Vec<(std::time::Instant, Vec<String>)>,
        seen_ids: HashSet<String>,
    }
    let log = Arc::new(Mutex::new(MockLog::default()));
    let log_srv = Arc::clone(&log);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop);

    let srv_thread = std::thread::spawn(move || {
        let mut report_seq = 0usize;
        while !stop_flag.load(std::sync::atomic::Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut req_line = String::new();
                    if reader.read_line(&mut req_line).is_err() || req_line.is_empty() {
                        continue;
                    }
                    let mut content_len = 0usize;
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).is_err() || line == "\r\n" || line == "\n" {
                            break;
                        }
                        if let Some((k, v)) = line.split_once(':')
                            && k.trim().eq_ignore_ascii_case("content-length")
                        {
                            content_len = v.trim().parse().unwrap_or(0);
                        }
                    }
                    let mut body = vec![0u8; content_len];
                    if content_len > 0 && reader.read_exact(&mut body).is_err() {
                        continue;
                    }
                    let path = req_line.split_whitespace().nth(1).unwrap_or("/");
                    let now_secs = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap()
                        .as_secs() as i64;
                    let (code, reason, resp_body) = if path.starts_with("/probe/agent/report") {
                        report_seq += 1;
                        let parsed: Value =
                            serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
                        let ids: Vec<String> = parsed["items"]
                            .as_array()
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|x| x["report_id"].as_str().map(str::to_owned))
                                    .collect()
                            })
                            .unwrap_or_default();
                        let mut g = log_srv.lock().unwrap();
                        g.reports.push((std::time::Instant::now(), ids.clone()));
                        match report_seq {
                            1 => (
                                503,
                                "Service Unavailable",
                                json!({"error": "temp_down"}).to_string(),
                            ),
                            2 => (200, "OK", "{}".to_owned()),
                            3 => (
                                200,
                                "OK",
                                json!({
                                    "accepted": 0,
                                    "deduplicated": 0,
                                    "config_version": 1,
                                    "server_time": now_secs
                                })
                                .to_string(),
                            ),
                            _ => {
                                let mut accepted = 0usize;
                                let mut dedup = 0usize;
                                for id in ids {
                                    if g.seen_ids.insert(id) {
                                        accepted += 1;
                                    } else {
                                        dedup += 1;
                                    }
                                }
                                (
                                    200,
                                    "OK",
                                    json!({
                                        "accepted": accepted,
                                        "deduplicated": dedup,
                                        "config_version": 1,
                                        "server_time": now_secs
                                    })
                                    .to_string(),
                                )
                            }
                        }
                    } else {
                        (
                            200,
                            "OK",
                            json!({
                                "config_version": 1,
                                "pending_tasks": [],
                                "server_time": now_secs
                            })
                            .to_string(),
                        )
                    };
                    let resp = format!(
                        "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                        resp_body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });

    let cfg_json = json!({
        "server_url": format!("http://{addr}"),
        "server_id": "ack-node",
        "device_token": format!("phubp.ack-node.{}", "b".repeat(64)),
    });
    fs::write(&cfg_path, serde_json::to_vec(&cfg_json).unwrap()).unwrap();
    fs::set_permissions(&cfg_path, fs::Permissions::from_mode(0o600)).unwrap();

    // Seed 1 offline item before starting agent.
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let seed = json!([{
        "report_id": "seed-offline-1",
        "ts": now_secs - 10,
        "boot_id": "boot-ack",
        "metrics": {
            "cpu_pct": 11.0, "cpu_steal_pct": 0.0, "load1": 0.1, "load5": 0.1, "load15": 0.1,
            "mem_total_bytes": 1073741824u64, "mem_avail_bytes": 536870912u64,
            "mem_used_bytes": 536870912u64, "mem_used_pct": 50.0,
            "swap_total_bytes": 0u64, "swap_free_bytes": 0u64,
            "swap_used_bytes": 0u64, "swap_used_pct": 0.0,
            "uptime_secs": 100u64, "nics": [], "net_rx_bytes_total": 0u64, "net_tx_bytes_total": 0u64
        }
    }]);
    fs::write(&spool_path, serde_json::to_vec(&seed).unwrap()).unwrap();
    fs::set_permissions(&spool_path, fs::Permissions::from_mode(0o600)).unwrap();

    let mut agent = Command::new(&agent_bin)
        .args([
            "run",
            "--config",
            cfg_path.to_str().unwrap(),
            "--spool",
            spool_path.to_str().unwrap(),
        ])
        .env("PERSONAL_HUB_AGENT_ALLOW_INSECURE_LOOPBACK", "1")
        .env("PERSONAL_HUB_PROBE_DISABLE_AUTO", "1")
        .env("PERSONAL_HUB_AGENT_POLL_SECS", "10")
        .env("PERSONAL_HUB_AGENT_BACKOFF_SECS", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    // Wait for 4 report attempts: 503 (+1s) -> 200 {} (+2s) -> 200 zero ack (+4s) -> 200 valid ack.
    let mut done = false;
    for _ in 0..100 {
        let count = log.lock().unwrap().reports.len();
        if count >= 4 && !spool_path.exists() {
            done = true;
            break;
        }
        thread::sleep(Duration::from_millis(150));
    }
    // Observe briefly after success to confirm no extra tight-loop report retries occur.
    thread::sleep(Duration::from_millis(600));
    let _ = Command::new("kill")
        .args(["-INT", &agent.id().to_string()])
        .status();
    let _ = agent.wait();
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = srv_thread.join();

    assert!(
        done,
        "agent must retry invalid acks and clear spool only after valid ack"
    );
    let g = log.lock().unwrap();
    assert_eq!(
        g.reports.len(),
        4,
        "expected exactly 4 report attempts (no tight loop), got {}",
        g.reports.len()
    );
    let (t1, ids1) = &g.reports[0];
    let (t2, ids2) = &g.reports[1];
    let (t3, ids3) = &g.reports[2];
    let (t4, ids4) = &g.reports[3];

    assert!(
        ids1.len() >= 2 && ids1[0] == "seed-offline-1",
        "attempt 1 must send seeded offline item first alongside startup metrics: {ids1:?}"
    );
    assert_eq!(
        ids2, ids1,
        "attempt 2 (after HTTP 503) must preserve exact report_ids & order"
    );
    assert_eq!(
        ids3, ids1,
        "attempt 3 (after HTTP 200 {{}}) must preserve exact report_ids & order"
    );
    assert_eq!(
        ids4, ids1,
        "attempt 4 (after HTTP 200 accepted=0/dedup=0) must preserve exact report_ids & order"
    );
    assert!(
        t2.duration_since(*t1) >= Duration::from_millis(750),
        "backoff after 503 too short: {:?}",
        t2.duration_since(*t1)
    );
    assert!(
        t3.duration_since(*t2) >= Duration::from_millis(1600),
        "backoff after 200 {{}} too short: {:?}",
        t3.duration_since(*t2)
    );
    assert!(
        t4.duration_since(*t3) >= Duration::from_millis(3200),
        "backoff after zero ack too short: {:?}",
        t4.duration_since(*t3)
    );
}

#[test]
fn probe_independent_https_origin_and_method_boundary() {
    for (origin, valid) in [
        ("https://agent.example.com", true),
        ("https://hub.example.com", false),
        ("https://agent.example.com/extra", false),
    ] {
        let f = Fixture::new();
        let owner = f.add("owner");
        let mut cmd = f.command();
        cmd.env("PERSONAL_HUB_PUBLIC_ORIGIN", "https://hub.example.com")
            .env("PERSONAL_HUB_AGENT_ORIGIN", origin)
            .env("PERSONAL_HUB_PROBE_DISABLE_AUTO", "1");
        let mut s = Server::start_command(&f, cmd);
        let hub = f.header(
            "hub.headers",
            &format!(
                "{}\nHost: hub.example.com\nX-Forwarded-Host: agent.example.com\n",
                fs::read_to_string(owner).unwrap()
            ),
        );
        let created = request(
            &f,
            &s.address,
            Some(&hub),
            "POST",
            "/probe/api/servers",
            Some(&json!({"id":"test-edge","name":"Test","region_code":"JP"})),
        );
        assert_eq!(created.status, 201);
        if valid {
            let command = created.body["install_command"].as_str().unwrap();
            assert!(command.contains("--server 'https://agent.example.com'"));
            assert!(!command.contains("hub.example.com"));
            let agent = f.header(
                "agent.headers",
                "Host: agent.example.com\nX-Forwarded-Host: hub.example.com\n",
            );
            for path in [
                "/",
                "/login",
                "/vault",
                "/probe/api/servers",
                "/auth/session",
                "/health",
                "/invite",
                "/service-worker.js",
            ] {
                assert_eq!(
                    request(&f, &s.address, Some(&agent), "GET", path, None).status,
                    404,
                    "{path}"
                );
            }
            for (path, method, wrong) in [
                ("/probe/agent/register", "POST", "GET"),
                ("/probe/agent/report", "POST", "GET"),
                ("/probe/agent/tasks", "GET", "POST"),
            ] {
                assert_eq!(
                    request(&f, &s.address, Some(&hub), method, path, None).status,
                    404
                );
                assert_eq!(
                    request(&f, &s.address, Some(&agent), wrong, path, None).status,
                    404
                );
                assert!(matches!(
                    request(&f, &s.address, Some(&agent), method, path, None).status,
                    400 | 401 | 422
                ));
            }
        } else {
            assert!(created.body["install_command"].is_null());
        }
        s.stop();
    }
}

#[test]
fn probe_fast_local_collect_agent_long_poll_and_local_cancel() {
    let agent_bin = Path::new(BINARY).with_file_name("personal-hub-agent");
    assert!(agent_bin.is_file(), "personal-hub-agent must be built");

    let f = Fixture::new();
    let owner_hdr = f.add("perf-owner");
    let slow_stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let slow_stop_h = std::sync::Arc::clone(&slow_stop);
    let (mock_url, stop_mock, mock_thread) = spawn_mock_http(move |path| {
        if path == "/chatgpt" || path == "/chatgpt/api" || path == "/chatgpt/trace" {
            let deadline = std::time::Instant::now() + Duration::from_secs(6);
            while std::time::Instant::now() < deadline
                && !slow_stop_h.load(std::sync::atomic::Ordering::Relaxed)
            {
                std::thread::sleep(Duration::from_millis(50));
            }
            (200, "text/html", "<html>slow</html>".to_owned())
        } else {
            (404, "text/plain", "missing".to_owned())
        }
    });

    let mut cmd = f.command();
    cmd.env("PERSONAL_HUB_PROBE_DISABLE_AUTO", "1")
        .env("PERSONAL_HUB_PROBE_ALLOW_LOOPBACK_TEST", "1")
        .env("PERSONAL_HUB_PROBE_SERVICE_MOCK_BASE", &mock_url);
    let mut s = Server::start_command(&f, cmd);

    // 1. Local manual collect_metrics returns completed synchronously with fresh snapshot.
    let t0 = std::time::Instant::now();
    let local_cm = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "POST",
        "/probe/api/servers/local-hub/tasks",
        Some(&json!({"task":"collect_metrics"})),
    );
    let local_elapsed = t0.elapsed();
    assert_eq!(local_cm.status, 200);
    assert_eq!(local_cm.body["state"], "completed");
    assert!(local_cm.body["result"]["latest_metrics"].is_object());
    assert!(local_cm.body["result"]["latest_disk"].is_object());
    assert!(local_cm.body["result"]["last_seen_at"].is_i64());
    assert!(
        local_elapsed < Duration::from_secs(2),
        "local collect_metrics should return synchronously, took {local_elapsed:?}"
    );

    // 2. Real remote agent without PERSONAL_HUB_AGENT_POLL_SECS uses production long-poll.
    let created = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "POST",
        "/probe/api/servers",
        Some(&json!({"id":"edge-lp","name":"长轮询测试"})),
    );
    assert_eq!(created.status, 201);
    let enroll_tok = created.body["enrollment_token"].as_str().unwrap();
    let (_, reg_body) = raw_http(
        &s.address,
        "POST",
        "/probe/agent/register",
        None,
        Some(&json!({
            "server_id": "edge-lp",
            "enrollment_token": enroll_tok,
            "agent_version": "0.1.0"
        })),
    );
    let dev_tok = reg_body["device_token"].as_str().unwrap();
    let cfg_path = f.directory.path().join("lp-agent.json");
    let spool_path = f.directory.path().join("lp-spool.json");
    fs::write(
        &cfg_path,
        serde_json::to_vec(&json!({
            "server_url": format!("http://{}", s.address),
            "server_id": "edge-lp",
            "device_token": dev_tok,
        }))
        .unwrap(),
    )
    .unwrap();
    fs::set_permissions(&cfg_path, fs::Permissions::from_mode(0o600)).unwrap();

    let mut agent = Command::new(&agent_bin)
        .args([
            "run",
            "--config",
            cfg_path.to_str().unwrap(),
            "--spool",
            spool_path.to_str().unwrap(),
        ])
        .env("PERSONAL_HUB_AGENT_ALLOW_INSECURE_LOOPBACK", "1")
        .env("PERSONAL_HUB_PROBE_DISABLE_AUTO", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let mut online = false;
    for _ in 0..50 {
        let ov = request(
            &f,
            &s.address,
            Some(&owner_hdr),
            "GET",
            "/probe/api/overview",
            None,
        );
        if ov.body["servers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["id"] == "edge-lp" && x["metrics"].is_object())
        {
            online = true;
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    assert!(online, "long-poll agent must report startup metrics");

    // Let the agent settle into its idle long-poll request.
    thread::sleep(Duration::from_millis(400));

    let t1 = std::time::Instant::now();
    let remote_cm = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "POST",
        "/probe/api/servers/edge-lp/tasks",
        Some(&json!({"task":"collect_metrics"})),
    );
    assert_eq!(remote_cm.status, 200);
    assert_eq!(remote_cm.body["state"], "pending");
    let remote_tid = remote_cm.body["task_id"].as_str().unwrap();
    let waited = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "GET",
        &format!("/probe/api/servers/edge-lp/tasks/{remote_tid}?wait=5&since_state=pending"),
        None,
    );
    let waited = if waited.body["state"] == "dispatched" {
        request(
            &f,
            &s.address,
            Some(&owner_hdr),
            "GET",
            &format!("/probe/api/servers/edge-lp/tasks/{remote_tid}?wait=5&since_state=dispatched"),
            None,
        )
    } else {
        waited
    };
    let remote_elapsed = t1.elapsed();
    assert_eq!(waited.status, 200);
    assert_eq!(
        waited.body["state"], "completed",
        "long-poll task must complete promptly: {:?}",
        waited.body
    );
    assert!(
        remote_elapsed < Duration::from_secs(5),
        "long-poll agent collect_metrics took too long: {remote_elapsed:?}"
    );

    let _ = Command::new("kill")
        .args(["-INT", &agent.id().to_string()])
        .status();
    let _ = agent.wait();

    // 3. Cancel a running local non-speedtest task and wake long-poll immediately.
    let svc_start = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "POST",
        "/probe/api/servers/local-hub/tasks",
        Some(&json!({"task":"service_check","service_id":"chatgpt","ip_version":4})),
    );
    assert_eq!(svc_start.status, 200);
    assert_eq!(svc_start.body["state"], "running");
    let svc_tid = svc_start.body["task_id"].as_str().unwrap().to_owned();

    let wait_addr = s.address.clone();
    let wait_owner = owner_hdr.clone();
    let wait_tid = svc_tid.clone();
    let wait_handle = std::thread::spawn(move || {
        let mut cmd = Command::new("curl");
        cmd.args([
            "--noproxy",
            "*",
            "--max-time",
            "15",
            "-sS",
            "-i",
            "-H",
            &format!("@{}", wait_owner.display()),
            &format!(
                "http://{wait_addr}/probe/api/servers/local-hub/tasks/{wait_tid}?wait=10&since_state=running"
            ),
        ]);
        let start = std::time::Instant::now();
        let out = cmd.output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let body = text
            .split_once("\r\n\r\n")
            .map(|(_, b)| serde_json::from_str::<Value>(b).unwrap_or(Value::Null))
            .unwrap_or(Value::Null);
        (start.elapsed(), body)
    });

    thread::sleep(Duration::from_millis(200));
    let cancel_resp = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "POST",
        &format!("/probe/api/servers/local-hub/tasks/{svc_tid}/cancel"),
        Some(&json!({})),
    );
    assert_eq!(cancel_resp.status, 200);
    assert_eq!(cancel_resp.body["cancelled"], true);

    let (cancel_wait_elapsed, cancel_wait_body) = wait_handle.join().unwrap();
    assert_eq!(cancel_wait_body["state"], "cancelled");
    assert!(
        cancel_wait_elapsed < Duration::from_secs(3),
        "cancelled local task should wake long-poll immediately, took {cancel_wait_elapsed:?}"
    );

    slow_stop.store(true, std::sync::atomic::Ordering::Relaxed);
    stop_mock.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = mock_thread.join();
    s.stop();
}

#[test]
fn probe_validation_utf8_keys_body_limits_and_unknown_schema_degrades() {
    let f = Fixture::new();
    let owner_hdr = f.add("probe-val-owner");
    let mut cmd = f.command();
    cmd.env("PERSONAL_HUB_PROBE_DISABLE_AUTO", "1");
    let mut s = Server::start_command(&f, cmd);

    // 1. UTF-8 API keys: rejected for ASCII header provider (abuseipdb), accepted & masked safely for query provider.
    let bad_utf8 = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "PUT",
        "/probe/api/api-keys",
        Some(&json!({"provider":"abuseipdb","api_key":"密钥测试一二三四五六"})),
    );
    assert_eq!(bad_utf8.status, 400);
    assert_eq!(bad_utf8.body["error"], "invalid_api_key");

    let ok_utf8 = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "PUT",
        "/probe/api/api-keys",
        Some(&json!({"provider":"ipinfo","api_key":"令牌一二三四五六七八"})),
    );
    assert_eq!(ok_utf8.status, 200);
    assert_eq!(ok_utf8.body["configured"], true);
    let hint = ok_utf8.body["hint"].as_str().unwrap();
    assert!(!hint.contains("令牌一二三四五六七八"));

    // 2. Strict parameter validation replaces silent clamping.
    for payload in [
        json!({"id":"bad-sort","name":"Bad","sort_order":1_000_000}),
        json!({"id":"bad-reset","name":"Bad","traffic_reset_day":32}),
        json!({"id":"bad-quota","name":"Bad","traffic_quota_gb":-1.0}),
    ] {
        let r = request(
            &f,
            &s.address,
            Some(&owner_hdr),
            "POST",
            "/probe/api/servers",
            Some(&payload),
        );
        assert_eq!(r.status, 400, "should reject {payload}");
    }
    let bad_offline = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "PUT",
        "/probe/api/settings",
        Some(&json!({"offline_timeout_secs":10})),
    );
    assert_eq!(bad_offline.status, 400);
    assert_eq!(bad_offline.body["error"], "invalid_json");

    let mut valid_settings = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "GET",
        "/probe/api/settings",
        None,
    )
    .body["config"]
        .clone();
    valid_settings["offline_timeout_secs"] = json!(10);
    let bad_offline_full = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "PUT",
        "/probe/api/settings",
        Some(&valid_settings),
    );
    assert_eq!(bad_offline_full.status, 400);
    assert_eq!(bad_offline_full.body["error"], "invalid_offline_timeout");

    let bad_prune = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "POST",
        "/probe/api/maintenance/prune",
        Some(&json!({"older_than_days":0})),
    );
    assert_eq!(bad_prune.status, 400);
    assert_eq!(bad_prune.body["error"], "invalid_retention_days");

    // Malformed query params return 400 instead of falling back silently.
    assert_eq!(
        request(
            &f,
            &s.address,
            Some(&owner_hdr),
            "GET",
            "/probe/api/servers/local-hub/metrics?range=invalid",
            None
        )
        .status,
        400
    );

    // 3. Per-route Agent body limits: register > 16 KiB and report > 512 KiB return 413.
    let big_reg = format!("{{\"pad\":\"{}\"}}", "x".repeat(17 * 1024));
    let reg_resp = request_text(
        &f,
        &s.address,
        None,
        "POST",
        "/probe/agent/register",
        Some(&big_reg),
    );
    assert_eq!(reg_resp.status, 413);
    assert_eq!(reg_resp.body["error"], "payload_too_large");

    let big_rep = format!("{{\"pad\":\"{}\"}}", "x".repeat(520 * 1024));
    let rep_resp = request_text(
        &f,
        &s.address,
        None,
        "POST",
        "/probe/agent/report",
        Some(&big_rep),
    );
    assert_eq!(rep_resp.status, 413);
    assert_eq!(rep_resp.body["error"], "payload_too_large");

    s.stop();

    // 4. Unrecognized probe.sqlite3 schema degrades probe to 503 without breaking business modules.
    let probe_db = f.db.parent().unwrap().join("probe.sqlite3");
    let _ = fs::remove_file(&probe_db);
    let foreign = rusqlite::Connection::open(&probe_db).unwrap();
    foreign
        .execute_batch(
            "PRAGMA application_id = 12345; CREATE TABLE unrelated(id INTEGER PRIMARY KEY);",
        )
        .unwrap();
    drop(foreign);

    let mut cmd2 = f.command();
    cmd2.env("PERSONAL_HUB_PROBE_DISABLE_AUTO", "1");
    let mut s2 = Server::start_command(&f, cmd2);
    assert_eq!(
        request(&f, &s2.address, Some(&owner_hdr), "GET", "/todos", None).status,
        200
    );
    let degraded = request(
        &f,
        &s2.address,
        Some(&owner_hdr),
        "GET",
        "/probe/api/overview",
        None,
    );
    assert_eq!(degraded.status, 503);
    assert_eq!(degraded.body["error"], "probe_db_unavailable");
    s2.stop();
}
