//! Explicit, isolated load; run the compiled test and normal Mox in one cgroup.
use super::hosted::{configure, identity, incoming, messages, provision, runtime};
use super::*;
use crate::support::mail_provider::MailProvider;

mod tls {
    //! Actual Caddy with fixture-only certificates, no ACME or system trust changes.
    use super::*;

    pub(super) struct Proxy {
        child: std::process::Child,
        port: u16,
        cert: PathBuf,
    }
    impl Proxy {
        pub(super) fn start(f: &Fixture, s: &Server) -> Self {
            let binary =
                PathBuf::from(std::env::var("PHUB_TEST_CADDY").expect("isolated Caddy binary"));
            assert!(binary.is_absolute() && binary.is_file());
            let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = socket.local_addr().unwrap().port();
            drop(socket);
            let runtime = runtime();
            let dir = runtime.parent().unwrap();
            let cert = dir.join("localhost.crt");
            let key = dir.join("localhost.key");
            let config = f.directory.path().join("Caddyfile");
            fs::write(&config,format!("{{\n admin off\n auto_https off\n}}\nhttps://localhost:{port} {{\n bind 127.0.0.1\n tls {} {}\n reverse_proxy {}\n}}\n",cert.display(),key.display(),s.address)).unwrap();
            let child = Command::new(binary)
                .arg("run")
                .arg("--config")
                .arg(config)
                .arg("--adapter")
                .arg("caddyfile")
                .current_dir(f.directory.path())
                .env("XDG_CONFIG_HOME", f.directory.path().join("caddy-config"))
                .env("XDG_DATA_HOME", f.directory.path().join("caddy-data"))
                .stdout(Stdio::null())
                .stderr(File::create(f.directory.path().join("caddy.log")).unwrap())
                .spawn()
                .unwrap();
            let mut proxy = Self { child, port, cert };
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                assert!(
                    proxy.child.try_wait().unwrap().is_none(),
                    "isolated Caddy exited"
                );
                let response = proxy.curl("/health").output().unwrap();
                if response.status.success() {
                    break;
                }
                assert!(Instant::now() < deadline, "isolated TLS proxy not ready");
                thread::sleep(Duration::from_millis(100));
            }
            proxy
        }
        fn curl(&self, path: &str) -> Command {
            let mut cmd = Command::new("curl");
            cmd.args([
                "--noproxy",
                "*",
                "--silent",
                "--show-error",
                "--fail",
                "--max-time",
                "30",
                "--cacert",
            ])
            .arg(&self.cert)
            .arg("--resolve")
            .arg(format!("localhost:{}:127.0.0.1", self.port))
            .arg(format!("https://localhost:{}{path}", self.port));
            cmd
        }
        pub(super) fn verify_blob(&self, f: &Fixture, h: &Path, hash: &str) {
            let output = NamedTempFile::new_in(f.directory.path()).unwrap();
            let generation = f.generations.lock().unwrap().get(h).unwrap().clone();
            let result = self
                .curl(&format!("/mail/blobs/{hash}"))
                .arg("--header")
                .arg(format!("@{}", h.display()))
                .args(["--header"])
                .arg(format!("X-Personal-Hub-Sync-Protocol: {SYNC_PROTOCOL}"))
                .args(["--header"])
                .arg(format!("X-Personal-Hub-Generation: {generation}"))
                .arg("--output")
                .arg(output.path())
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "large MIME download through verified TLS failed"
            );
            assert_eq!(super::hash(&fs::read(output.path()).unwrap()), hash);
        }
        pub(super) fn status(&self) -> Value {
            rss(self.child.id())
        }
    }
    impl Drop for Proxy {
        fn drop(&mut self) {
            if self.child.try_wait().ok().flatten().is_none() {
                let _ = Command::new("kill")
                    .args(["-TERM", &self.child.id().to_string()])
                    .status();
                let _ = self.child.wait();
            }
        }
    }
}

fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn cgroup_file(name: &str) -> Option<String> {
    let groups = fs::read_to_string("/proc/self/cgroup").ok()?;
    let path = groups.lines().find_map(|line| line.strip_prefix("0::"))?;
    fs::read_to_string(
        Path::new("/sys/fs/cgroup")
            .join(path.trim_start_matches('/'))
            .join(name),
    )
    .ok()
}

fn rss(pid: u32) -> Value {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    let values: HashMap<_, _> = status
        .lines()
        .filter_map(|line| line.split_once(':'))
        .collect();
    json!({"pid":pid,"rss":values.get("VmRSS"),"peak_rss":values.get("VmHWM"),"threads":values.get("Threads")})
}

fn record(samples: &mut Vec<Value>, stage: &str, hub: u32, started: Instant) {
    let mox: u32 = std::env::var("PHUB_TEST_MOX_PID").unwrap().parse().unwrap();
    samples.push(json!({"stage":stage,"elapsed_ms":started.elapsed().as_millis(),"hub":rss(hub),"mox":rss(mox),"memory_current":cgroup_file("memory.current"),"memory_peak":cgroup_file("memory.peak"),"memory_events":cgroup_file("memory.events"),"swap_current":cgroup_file("memory.swap.current"),"cpu_stat":cgroup_file("cpu.stat")}));
}

fn upload(f: &Fixture, s: &Server, h: &Path, data: &[u8]) -> Value {
    let mut file = NamedTempFile::new_in(f.directory.path()).unwrap();
    file.write_all(data).unwrap();
    file.as_file().sync_all().unwrap();
    let generation = f.generations.lock().unwrap().get(h).unwrap().clone();
    let result = Command::new("curl")
        .args([
            "--noproxy",
            "*",
            "--silent",
            "--show-error",
            "--fail",
            "--max-time",
            "30",
            "--request",
            "POST",
            "--header",
            "Content-Type: application/octet-stream",
            "--header",
        ])
        .arg(format!("X-Personal-Hub-Sync-Protocol: {SYNC_PROTOCOL}"))
        .arg("--header")
        .arg(format!("X-Personal-Hub-Generation: {generation}"))
        .arg("--header")
        .arg(format!("@{}", h.display()))
        .arg("--data-binary")
        .arg(format!("@{}", file.path().display()))
        .arg(format!("http://{}/mail/blobs", s.address))
        .output()
        .unwrap();
    assert!(result.status.success(), "blob upload failed");
    serde_json::from_slice(&result.stdout).unwrap()
}

fn wait_operation(f: &Fixture, s: &Server, h: &Path, id: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        let current = object(f, s, h, "operations", id);
        if !matches!(
            current["data"]["state"].as_str(),
            Some("queued" | "in_flight")
        ) {
            return current;
        }
        assert!(
            Instant::now() < deadline,
            "resource operation timed out: {id}"
        );
        thread::sleep(Duration::from_millis(100));
    }
}

fn start_operation(f: &Fixture, s: &Server, h: &Path, id: &str, account: &str, action: Value) {
    assert_eq!(call(f,s,h,"POST","/mail/operations",Some(&json!({"request_id":format!("queue-{id}"),"id":id,"base_version":0,"account_id":account,"action":action,"confirm":true}))).status,200);
    assert_eq!(
        call(
            f,
            s,
            h,
            "POST",
            &format!("/mail/operations/{id}/execute"),
            Some(&json!({"request_id":format!("execute-{id}"),"base_version":1,"confirm":true}))
        )
        .status,
        200
    );
}

#[test]
#[ignore = "isolated release Mox/Hub combined cgroup resource acceptance"]
fn mail_hosted_combined_resource_load() {
    assert_eq!(std::env::var("PHUB_MAIL_RESOURCE_RUN").as_deref(), Ok("1"));
    let destination = PathBuf::from(std::env::var("PHUB_MAIL_RESOURCE_REPORT").unwrap());
    assert!(destination.is_absolute());
    let started = Instant::now();
    let mut samples = vec![];
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let peer = MailProvider::start();
    for i in 0..40 {
        peer.add_graph_message(&format!("resource-{i}"), &format!("Resource source {i}"));
    }
    let mut command = f.command();
    configure(&mut command, &peer);
    let mut s = Server::start_command(&f, command);
    let proxy = tls::Proxy::start(&f, &s);
    let h = browser(&f, &s, &key);
    thread::sleep(Duration::from_secs(2));
    record(&mut samples, "idle", s.pid, started);
    let (account, address) = identity();
    provision(&f, &s, &h, &account, &address);
    incoming(&address);
    create_account(&f, &s, &h, "resource-graph", "graph", "graph");
    super::graph_connect(&f, &s, &h, &peer, "resource-graph", json!({}));
    create_account(&f, &s, &h, "resource-gmail", "gmail", "gmail");
    super::gmail::connect(&f, &s, &h, &peer, "resource-gmail", false);
    record(&mut samples, "three_sources_connected", s.pid, started);
    // Ten distinct blobs prevent content-addressed dedup from shrinking this load.
    let mut attachments = vec![];
    let mut expected = vec![];
    for n in 0..10u8 {
        let bytes: Vec<u8> = (0..2 * 1024 * 1024)
            .map(|i| ((i * 31 + i / 251) % 251) as u8 ^ n)
            .collect();
        let blob = upload(&f, &s, &h, &bytes);
        assert_eq!(blob["bytes"], 2 * 1024 * 1024);
        expected.push((blob["hash"].as_str().unwrap().to_owned(), bytes.len()));
        attachments.push(json!({"hash":blob["hash"],"bytes":blob["bytes"],"name":format!("resource-{n}.bin"),"content_type":"application/octet-stream"}));
    }
    let subject = format!("Resource 10 x 2MiB {account}");
    let mut data = draft_data(&account, &subject);
    data["to"] = json!([{"name":"Synthetic receiver","address":"ok@mx-fixture.test"}]);
    data["attachments"] = json!(attachments);
    draft(&f, &s, &h, "resource-large-draft", data);
    record(&mut samples, "20MiB_uploaded", s.pid, started);
    start_operation(
        &f,
        &s,
        &h,
        "resource-large-send",
        &account,
        json!({"type":"send","draft_id":"resource-large-draft","draft_version":1,"retry_of":null,"duplicate_warning_ack":false}),
    );
    for provider in ["resource-graph", "resource-gmail"] {
        start_operation(
            &f,
            &s,
            &h,
            &format!("initial-{provider}"),
            provider,
            json!({"type":"sync"}),
        );
    }
    let sent = wait_operation(&f, &s, &h, "resource-large-send");
    assert_eq!(sent["data"]["state"], "accepted", "{sent}");
    for provider in ["resource-graph", "resource-gmail"] {
        let synced = wait_operation(&f, &s, &h, &format!("initial-{provider}"));
        assert_eq!(synced["data"]["state"], "confirmed", "{synced}");
    }
    record(&mut samples, "large_send_plus_two_syncs", s.pid, started);
    // Explicitly overlap all three full source scans, including the large Sent MIME.
    for provider in [&account, "resource-graph", "resource-gmail"] {
        start_operation(
            &f,
            &s,
            &h,
            &format!("parallel-{provider}"),
            provider,
            json!({"type":"sync"}),
        );
    }
    for provider in [&account, "resource-graph", "resource-gmail"] {
        let synced = wait_operation(&f, &s, &h, &format!("parallel-{provider}"));
        assert_eq!(synced["data"]["state"], "confirmed", "{synced}");
    }
    record(&mut samples, "three_parallel_syncs", s.pid, started);
    let sent_copy = messages(&f, &s, &h, &account)
        .into_iter()
        .find(|m| m["data"]["subject"] == subject)
        .unwrap();
    assert_eq!(sent_copy["data"]["content_complete"], true);
    assert_eq!(
        sent_copy["data"]["attachments"].as_array().unwrap().len(),
        10
    );
    for (n, (hash, size)) in expected.iter().enumerate() {
        assert_eq!(sent_copy["data"]["attachments"][n]["blob"], *hash);
        assert_eq!(bytes(&f, hash).len(), *size);
    }
    let mime = bytes(&f, sent_copy["data"]["mime"]["hash"].as_str().unwrap());
    assert!(
        mime.len() > 25 * 1024 * 1024,
        "exercise MIME beyond previous 25MiB bound"
    );
    let parsed = mail_parser::MessageParser::default().parse(&mime).unwrap();
    for (n, attachment) in parsed.attachments().enumerate() {
        let content = attachment.decoded();
        assert_eq!(hash(content.as_ref()), expected[n].0);
    }
    drop(parsed);
    drop(mime);
    proxy.verify_blob(&f, &h, sent_copy["data"]["mime"]["hash"].as_str().unwrap());
    let receiver = PathBuf::from(std::env::var("PHUB_TEST_SMTP_STATE").unwrap());
    let delivery = fs::read_to_string(receiver.join("delivered.jsonl")).unwrap();
    let received = delivery
        .lines()
        .rev()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find_map(|row| {
            let raw = fs::read(receiver.join(format!("{}.eml", row["sha256"].as_str()?))).ok()?;
            let parsed = mail_parser::MessageParser::default().parse(&raw)?;
            if parsed.subject() != Some(subject.as_str()) {
                return None;
            }
            Some(
                parsed
                    .attachments()
                    .map(|a| hash(a.decoded().as_ref()))
                    .collect::<Vec<_>>(),
            )
        })
        .expect("large message delivered to real SMTP peer");
    assert_eq!(
        received,
        expected
            .iter()
            .map(|(hash, _)| hash.clone())
            .collect::<Vec<_>>()
    );
    record(
        &mut samples,
        "actual_20MiB_attachments_verified",
        s.pid,
        started,
    );
    for n in 0..25 {
        assert_eq!(
            call(
                &f,
                &s,
                &h,
                "GET",
                &format!("/mail/messages?account_id={account}&limit=100"),
                None
            )
            .status,
            200
        );
        if n % 5 == 0 {
            thread::sleep(Duration::from_millis(100));
        }
    }
    thread::sleep(Duration::from_secs(3));
    record(&mut samples, "settled", s.pid, started);
    let report = json!({"success":true,"payload_bytes":20*1024*1024,"attachment_count":10,"graph_source_messages":messages(&f,&s,&h,"resource-graph").len(),"gmail_source_messages":messages(&f,&s,&h,"resource-gmail").len(),"gmail":"controlled official API peer with pagination","mox":"normal serve patched v0.0.17; real loopback SMTP","caddy":proxy.status(),"includes":"Hub, Mox parent/child, Caddy TLS, source peers and test driver when launched by shared cgroup wrapper","limits":{"cpu_max":cgroup_file("cpu.max"),"cpus":cgroup_file("cpuset.cpus.effective"),"memory_max":cgroup_file("memory.max"),"memory_high":cgroup_file("memory.high"),"swap_max":cgroup_file("memory.swap.max")},"samples":samples});
    fs::write(destination, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    println!(
        "Combined resources: 3 sources; 10 x 2MiB upload/send/SMTP/Sent verified; {}ms",
        started.elapsed().as_millis()
    );
    s.stop();
}
