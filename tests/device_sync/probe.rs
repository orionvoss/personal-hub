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
            "group_name": "主力",
            "provider": "DMIT",
            "traffic_quota_gb": 100.0,
            "traffic_reset_day": 1,
            "traffic_mode": "both",
            "billing": {
                "purchase_price": "36.90",
                "renewal_price": "120.00",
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
            "group_name": "国内",
            "provider": "Aliyun",
            "billing": {
                "purchase_price": "99.00",
                "renewal_price": "300.00",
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

    // 8. Exact multi-currency billing summary (no float cross-currency mixing).
    let bill = request(
        &f,
        &s.address,
        Some(&owner_hdr),
        "GET",
        "/probe/api/billing",
        None,
    );
    assert_eq!(bill.status, 200);
    let by_c = bill.body["summary"]["by_currency"].as_array().unwrap();
    assert_eq!(by_c.len(), 2);
    let usd = by_c.iter().find(|c| c["currency"] == "USD").unwrap();
    assert_eq!(usd["monthly_renewal"], "10.00");
    assert_eq!(usd["annual_renewal"], "120.00");
    let cny = by_c.iter().find(|c| c["currency"] == "CNY").unwrap();
    assert_eq!(cny["monthly_renewal"], "25.00");
    assert_eq!(cny["annual_renewal"], "300.00");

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

    let (mock_url, stop_mock, mock_thread) = spawn_mock_http(|path| match path {
        "/chatgpt" => (200, "text/plain", "fl=1\nloc=HK\n".to_owned()),
        "/claude" => (403, "text/html", "app-unavailable-in-region".to_owned()),
        "/google" => (
            200,
            "text/html",
            "Our systems have detected unusual traffic".to_owned(),
        ),
        "/youtube" => (200, "text/html", "<html>ok</html>".to_owned()),
        "/ipv4" => (200, "text/plain", "203.0.113.55\n".to_owned()),
        _ => (404, "text/plain", "missing".to_owned()),
    });

    let start_server = |f: &Fixture, addr: &str| {
        let mut cmd = f.command();
        cmd.env("PERSONAL_HUB_BIND", addr)
            .env("PERSONAL_HUB_PROBE_DISABLE_AUTO", "1")
            .env("PERSONAL_HUB_PROBE_ALLOW_LOOPBACK_TEST", "1")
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
            c["service_id"] == "chatgpt" && c["status"] == "available" && c["region"] == "HK"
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
