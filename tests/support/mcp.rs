//! Real official-SDK stdio clients, sharing the existing process/device/HTTP fixtures.
use super::*;
use rmcp::{
    RoleClient, ServiceExt, model::*, service::RunningService, transport::TokioChildProcess,
};
use std::io::{BufRead, BufReader};

pub(crate) fn adapter_config(f: &Fixture, address: &str, name: &str, writes: bool) -> PathBuf {
    adapter_config_for(f, &format!("http://{address}"), name, writes)
}

pub(crate) fn adapter_config_for(f: &Fixture, origin: &str, name: &str, writes: bool) -> PathBuf {
    let state = f.directory.path().join(format!("{name}-state"));
    let body =
        json!({"service_url":origin,"state_dir":state,"allow_writes":writes,"timeout_seconds":2});
    f.header(&format!("{name}.json"), &body.to_string())
}

pub(crate) fn mcp_config(
    f: &Fixture,
    address: &str,
    header: &Path,
    name: &str,
    writes: bool,
) -> PathBuf {
    let state = f.directory.path().join(format!("{name}-state"));
    if !state.exists() {
        fs::create_dir(&state).unwrap();
        fs::set_permissions(&state, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let raw = fs::read_to_string(header).unwrap();
    let token = raw.trim().strip_prefix("Authorization: Bearer ").unwrap();
    let id = token.split('.').nth(1).unwrap();
    let secret = Sha256::digest(id.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let auth = json!({"format":1,"service_url":format!("http://{address}"),"client_id":id,"client_secret":secret,"session_token":token});
    let mut auth_file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(state.join("login.json"))
        .unwrap();
    auth_file.write_all(auth.to_string().as_bytes()).unwrap();
    adapter_config(f, address, name, writes)
}

fn cached_validator(schema: Value) -> std::sync::Arc<jsonschema::Validator> {
    use std::sync::{Arc, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<String, Arc<jsonschema::Validator>>>> = OnceLock::new();
    let key = schema.to_string();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(existing) = cache.lock().unwrap().get(&key).cloned() {
        return existing;
    }
    let compiled = Arc::new(jsonschema::validator_for(&schema).unwrap());
    cache.lock().unwrap().insert(key, compiled.clone());
    compiled
}

pub(crate) struct Mcp {
    pub(crate) service: Option<RunningService<RoleClient, ClientConfig>>,
    outputs: HashMap<String, std::sync::Arc<jsonschema::Validator>>,
    pub(crate) pid: u32,
    database: PathBuf,
    pub(crate) log: PathBuf,
}
impl Mcp {
    pub(crate) async fn start(f: &Fixture, config: &Path, version: ProtocolVersion) -> Self {
        Self::start_command(f, config, version, f.command()).await
    }

    pub(crate) async fn start_command(
        f: &Fixture,
        config: &Path,
        version: ProtocolVersion,
        command: Command,
    ) -> Self {
        let log = NamedTempFile::new_in(f.directory.path())
            .unwrap()
            .keep()
            .unwrap()
            .1;
        let mut command = tokio::process::Command::from(command);
        command.args(["mcp", "--config"]).arg(config);
        let (transport, _) = TokioChildProcess::builder(command)
            .stderr(File::create(&log).unwrap())
            .spawn()
            .unwrap();
        let pid = transport.id().unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while !super::process::owns_process(pid, &f.db) && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        assert!(super::process::owns_process(pid, &f.db));
        let client = ClientConfig::new(
            ClientCapabilities::default(),
            Implementation::new("personal-hub-acceptance", "1"),
        )
        .with_protocol_version(version);
        let service = client
            .serve(transport)
            .await
            .expect("official SDK stdio initialization");
        let outputs = service
            .list_all_tools()
            .await
            .unwrap()
            .into_iter()
            .map(|tool| {
                let schema = Value::Object(tool.output_schema.unwrap().as_ref().clone());
                (tool.name.into_owned(), cached_validator(schema))
            })
            .collect();
        Self {
            service: Some(service),
            outputs,
            pid,
            database: f.db.clone(),
            log,
        }
    }
    pub(crate) async fn call(&self, name: &str, arguments: Value) -> Value {
        let result = self
            .service
            .as_ref()
            .unwrap()
            .call_tool(
                CallToolRequestParams::new(name.to_owned())
                    .with_arguments(arguments.as_object().unwrap().clone()),
            )
            .await
            .unwrap();
        let value = result
            .structured_content
            .expect("machine-readable MCP result");
        if let Some(schema) = self.outputs.get(name) {
            assert!(
                schema.is_valid(&value),
                "output schema mismatch for {name}: {value}"
            );
        }
        assert_eq!(
            result.is_error,
            Some(!matches!(
                value["outcome"].as_str(),
                Some("read" | "confirmed")
            ))
        );
        value
    }
    pub(crate) async fn ok(&self, name: &str, arguments: Value) -> Value {
        let result = self.call(name, arguments).await;
        assert!(
            matches!(result["outcome"].as_str(), Some("read" | "confirmed")),
            "{name}: {result}"
        );
        result["data"].clone()
    }
    pub(crate) async fn baseline(&self) {
        let result = self.ok("baseline_sync", json!({"page_size":2})).await;
        assert_eq!(result["complete"], true);
    }
    pub(crate) async fn close(&mut self) {
        assert!(super::process::owns_process(self.pid, &self.database));
        self.service.take().unwrap().cancel().await.unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Path::new(&format!("/proc/{}", self.pid)).exists() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(
            !Path::new(&format!("/proc/{}", self.pid)).exists(),
            "MCP process did not exit"
        );
    }
}
impl Drop for Mcp {
    fn drop(&mut self) {
        if let Some(service) = self.service.take() {
            assert!(
                super::process::owns_process(self.pid, &self.database),
                "MCP fixture executable/database mismatch"
            );
            service.cancellation_token().cancel();
        }
    }
}

// Byte-level peer complements, and does not replace, the official SDK client.
pub(crate) struct RawMcp {
    child: Child,
    input: Option<std::process::ChildStdin>,
    output: std::sync::mpsc::Receiver<String>,
    database: PathBuf,
    pub(crate) log: PathBuf,
}
impl RawMcp {
    pub(crate) fn start(f: &Fixture, config: &Path) -> Self {
        let log = NamedTempFile::new_in(f.directory.path())
            .unwrap()
            .keep()
            .unwrap()
            .1;
        let mut child = f
            .command()
            .args(["mcp", "--config"])
            .arg(config)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(File::create(&log).unwrap())
            .spawn()
            .unwrap();
        let input = child.stdin.take();
        let output = child.stdout.take().unwrap();
        let (sender, receiver) = std::sync::mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                if sender.send(line.unwrap()).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            input,
            output: receiver,
            database: f.db.clone(),
            log,
        }
    }
    pub(crate) fn send(&mut self, value: Value) {
        let input = self.input.as_mut().unwrap();
        writeln!(input, "{value}").unwrap();
        input.flush().unwrap();
    }
    pub(crate) fn receive(&self) -> Value {
        let line = self
            .output
            .recv_timeout(Duration::from_secs(8))
            .expect("MCP response timeout");
        let value: Value =
            serde_json::from_str(&line).expect("stdout must contain only JSON protocol messages");
        assert_eq!(value["jsonrpc"], "2.0");
        value
    }
    pub(crate) fn initialize(&mut self, version: &str) -> Value {
        self.send(json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":version,"capabilities":{},"clientInfo":{"name":"raw-contract-peer","version":"1"}}}));
        let response = self.receive();
        self.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
        response
    }
    pub(crate) fn call(&mut self, id: i64, name: &str, arguments: Value) -> Value {
        self.send(json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":arguments}}));
        let response = self.receive();
        assert_eq!(response["id"], id);
        response
    }
    pub(crate) fn kill(&mut self) {
        assert!(super::process::owns_process(
            self.child.id(),
            &self.database
        ));
        self.child.kill().unwrap();
        self.child.wait().unwrap();
        self.input.take();
    }
}
impl Drop for RawMcp {
    fn drop(&mut self) {
        if self.child.try_wait().unwrap().is_none()
            && super::process::owns_process(self.child.id(), &self.database)
        {
            self.input.take();
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline {
                if self.child.try_wait().unwrap().is_some() {
                    return;
                }
                thread::sleep(Duration::from_millis(10));
            }
            self.child.kill().unwrap();
            self.child.wait().unwrap();
        }
    }
}

/// One-shot faults in a test-owned loopback proxy. Never part of production.
/// 1=drop before forwarding, 2=lose response after commit, 3=hold response,
/// 4=redirect to a receiver, 5=corrupt next baseline, 6=hold a write or login before forwarding.
type CapturedWrites = std::sync::Arc<Mutex<Vec<(String, Vec<u8>)>>>;
pub(crate) struct McpProxy {
    pub(crate) address: String,
    pub(crate) fault: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    pub(crate) committed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub(crate) release: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub(crate) writes: CapturedWrites,
    pub(crate) redirected: std::sync::Arc<std::sync::atomic::AtomicBool>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}
impl McpProxy {
    pub(crate) fn start(target: &str) -> Self {
        Self::start_on(
            std::net::TcpListener::bind("127.0.0.1:0").unwrap(),
            target,
            Some,
        )
    }

    pub(crate) fn start_on<S: std::io::Read + std::io::Write>(
        listener: std::net::TcpListener,
        target: &str,
        wrap: impl Fn(std::net::TcpStream) -> Option<S> + Clone + Send + 'static,
    ) -> Self {
        use std::{
            io::Read,
            net::TcpStream,
            sync::{
                Arc,
                atomic::{AtomicBool, AtomicUsize, Ordering},
            },
        };
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let target = target.to_owned();
        let fault = Arc::new(AtomicUsize::new(0));
        let committed = Arc::new(AtomicBool::new(false));
        let redirected = Arc::new(AtomicBool::new(false));
        let release = Arc::new(AtomicBool::new(false));
        let writes = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (t_fault, t_committed, t_release, t_writes, t_stop, t_redirected, t_address) = (
            fault.clone(),
            committed.clone(),
            release.clone(),
            writes.clone(),
            stop.clone(),
            redirected.clone(),
            address.clone(),
        );
        let worker = thread::spawn(move || {
            let mut children = Vec::new();
            while !t_stop.load(Ordering::SeqCst) {
                let (stream, _) = match listener.accept() {
                    Ok(pair) => pair,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                        continue;
                    }
                    Err(_) => break,
                };
                let (target, fault, committed, release, writes, stop, redirected, address) = (
                    target.clone(),
                    t_fault.clone(),
                    t_committed.clone(),
                    t_release.clone(),
                    t_writes.clone(),
                    t_stop.clone(),
                    t_redirected.clone(),
                    t_address.clone(),
                );
                let wrap = wrap.clone();
                children.push(thread::spawn(move||{
                    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                    let Some(mut stream) = wrap(stream) else { return; };
                    let mut request=Vec::new();let mut header_end=None;let mut expected=0;
                    loop {
                        let mut buffer=[0;4096];let count=match stream.read(&mut buffer){Ok(0)|Err(_)=>return,Ok(n)=>n};request.extend_from_slice(&buffer[..count]);
                        if header_end.is_none() && let Some(at)=request.windows(4).position(|v|v==b"\r\n\r\n") {
                            header_end=Some(at+4);
                            let headers=String::from_utf8_lossy(&request[..at]);
                            let length=headers.lines().find_map(|line|line.split_once(':').filter(|(key,_)|key.eq_ignore_ascii_case("content-length")).and_then(|(_,v)|v.trim().parse::<usize>().ok())).unwrap_or(0);
                            expected=at+4+length;
                        }
                        if header_end.is_some()&&request.len()>=expected {break;}
                        if request.len()>128*1024 {return;}
                    }
                    let header_end=header_end.unwrap();let headers=String::from_utf8_lossy(&request[..header_end]);
                    let first=headers.lines().next().unwrap();let parts=first.split_whitespace().collect::<Vec<_>>();let method=parts[0];let path=parts[1].to_owned();
                    if path=="/credential-collector" {redirected.store(true,Ordering::SeqCst);return;}
                    let business=method!="GET" && (path=="/finance/commands"||path.starts_with("/events")||path.starts_with("/todos")||path.starts_with("/event-series"));
                    let login=method=="POST" && path=="/auth/login";
                    if business {writes.lock().unwrap().push((path.clone(),request[header_end..].to_vec()));}
                    let active=if business||login||path.starts_with("/sync/changes") {fault.swap(0,Ordering::SeqCst)}else{0};
                    if active==1&&business {return;}
                    if active==4&&business {
                        let response=format!("HTTP/1.1 307 Temporary Redirect\r\nLocation: http://{address}/credential-collector\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");let _=stream.write_all(response.as_bytes());return;
                    }
                    if active==6&&(business||login) {
                        committed.store(true,Ordering::SeqCst);
                        let deadline=Instant::now()+Duration::from_secs(5);
                        while !release.load(Ordering::SeqCst)&&!stop.load(Ordering::SeqCst)&&Instant::now()<deadline{thread::sleep(Duration::from_millis(2));}
                    }
                    let mut outgoing=Vec::new();
                    for line in headers.lines() {if !line.is_empty()&&!line.to_ascii_lowercase().starts_with("connection:"){outgoing.extend_from_slice(line.as_bytes());outgoing.extend_from_slice(b"\r\n");}}
                    outgoing.extend_from_slice(b"Connection: close\r\n\r\n");outgoing.extend_from_slice(&request[header_end..]);
                    let mut upstream=match TcpStream::connect(&target){Ok(s)=>s,Err(_)=>return};
                    upstream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();if upstream.write_all(&outgoing).is_err(){return;}
                    let mut response=Vec::new();if upstream.read_to_end(&mut response).is_err(){return;}
                    if business {committed.store(true,Ordering::SeqCst);}
                    if active==2&&business {return;}
                    if active==3&&business {
                        let deadline=Instant::now()+Duration::from_secs(5);
                        while !release.load(Ordering::SeqCst)&&!stop.load(Ordering::SeqCst)&&Instant::now()<deadline{thread::sleep(Duration::from_millis(2));}
                    }
                    if active==5&&path.starts_with("/sync/changes") {
                        let start=response.windows(4).position(|v|v==b"\r\n\r\n").unwrap()+4;
                        let mut body:Value=serde_json::from_slice(&response[start..]).unwrap();
                        if let Some(change)=body["changes"].as_array_mut().unwrap().first_mut(){change["entity_type"]=json!("unknown_future_type");}
                        let body=body.to_string();response=format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).into_bytes();
                    }
                    let _=stream.write_all(&response);
                }));
            }
            for child in children {
                child.join().unwrap();
            }
        });
        Self {
            address,
            fault,
            committed,
            release,
            writes,
            redirected,
            stop,
            worker: Some(worker),
        }
    }
    pub(crate) fn arm(&self, mode: usize) {
        use std::sync::atomic::Ordering;
        self.committed.store(false, Ordering::SeqCst);
        self.release.store(false, Ordering::SeqCst);
        self.fault.store(mode, Ordering::SeqCst);
    }
    pub(crate) fn wait_commit(&self) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !self.committed.load(std::sync::atomic::Ordering::SeqCst) && Instant::now() < deadline
        {
            thread::sleep(Duration::from_millis(2));
        }
        assert!(self.committed.load(std::sync::atomic::Ordering::SeqCst));
    }
}
impl Drop for McpProxy {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        self.release
            .store(true, std::sync::atomic::Ordering::SeqCst);
        self.worker.take().unwrap().join().unwrap();
    }
}
