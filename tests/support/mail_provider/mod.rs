//! One isolated HTTP peer for the pinned Graph/cloud-mail protocol paths.
//! Compiled only into tests; all accounts, credentials and messages are synthetic.
mod providers;

pub(crate) use providers::{CLOUD_PASSWORD, GMAIL_ATTACHMENT, GRAPH_ATTACHMENT, GRAPH_MIME};

use providers::{
    GmailState, cloud_dispatch, cloud_message, gmail_dispatch, graph_dispatch, graph_message,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

struct Request {
    method: String,
    url: reqwest::Url,
    headers: BTreeMap<String, String>,
    bytes: Vec<u8>,
}

struct Response {
    status: u16,
    content_type: &'static str,
    headers: Vec<(&'static str, String)>,
    bytes: Vec<u8>,
}

fn json_response(status: u16, value: Value) -> Response {
    Response {
        status,
        content_type: "application/json",
        headers: Vec::new(),
        bytes: serde_json::to_vec(&value).unwrap(),
    }
}

fn bytes_response(content_type: &'static str, bytes: Vec<u8>) -> Response {
    Response {
        status: 200,
        content_type,
        headers: Vec::new(),
        bytes,
    }
}

fn read_request(stream: &mut TcpStream) -> Option<Request> {
    let mut bytes = Vec::new();
    let mut buffer = [0; 4096];
    let header_end;
    loop {
        let n = stream.read(&mut buffer).ok()?;
        if n == 0 {
            return None;
        }
        bytes.extend_from_slice(&buffer[..n]);
        if let Some(p) = bytes.windows(4).position(|v| v == b"\r\n\r\n") {
            header_end = p + 4;
            break;
        }
        if bytes.len() > 64 * 1024 {
            return None;
        }
    }
    let header = std::str::from_utf8(&bytes[..header_end]).ok()?;
    let mut lines = header.lines();
    let mut first = lines.next()?.split_whitespace();
    let method = first.next()?.to_owned();
    let url = reqwest::Url::parse(&format!("http://peer.invalid{}", first.next()?)).ok()?;
    let headers: BTreeMap<String, String> = lines
        .filter_map(|line| {
            line.split_once(':')
                .map(|(k, v)| (k.to_ascii_lowercase(), v.trim().to_owned()))
        })
        .collect();
    let length = headers
        .get("content-length")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    if length > 32 * 1024 * 1024 {
        return None;
    }
    while bytes.len() < header_end + length {
        let n = stream.read(&mut buffer).ok()?;
        if n == 0 {
            return None;
        }
        bytes.extend_from_slice(&buffer[..n]);
    }
    Some(Request {
        method,
        url,
        headers,
        bytes: bytes[header_end..header_end + length].to_vec(),
    })
}

fn write_response(stream: &mut TcpStream, response: Response) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {} Mock\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n",
        response.status,
        response.content_type,
        response.bytes.len()
    )?;
    for (name, value) in response.headers {
        write!(stream, "{name}: {value}\r\n")?;
    }
    stream.write_all(b"\r\n")?;
    stream.write_all(&response.bytes)
}

fn fail(state: &mut State, code: &str) -> Option<Response> {
    state.errors.push(code.to_owned());
    Some(json_response(
        400,
        json!({"error":"isolated_protocol_mismatch"}),
    ))
}

fn oauth_authorize(
    state: &mut State,
    query: &BTreeMap<String, String>,
    code: &str,
) -> Option<Response> {
    if query.get("code_challenge_method").map(String::as_str) != Some("S256") {
        return fail(state, "PKCE missing");
    }
    state.challenge = query.get("code_challenge").cloned();
    let mut location = reqwest::Url::parse(query.get("redirect_uri")?).ok()?;
    location
        .query_pairs_mut()
        .append_pair("code", code)
        .append_pair("state", query.get("state")?);
    Some(Response {
        status: 302,
        content_type: "text/plain",
        headers: vec![("Location", location.into())],
        bytes: vec![],
    })
}

fn oauth_token(
    state: &mut State,
    request: &Request,
    client: (&str, &str),
    expected_code: Option<&str>,
    expected_refresh: &str,
    revoked: &mut bool,
    token_body: impl FnOnce(&State) -> Value,
) -> Option<Response> {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use sha2::{Digest, Sha256};

    let form = reqwest::Url::parse(&format!(
        "http://peer.invalid/?{}",
        String::from_utf8_lossy(&request.bytes)
    ))
    .ok()?;
    let fields: BTreeMap<_, _> = form.query_pairs().into_owned().collect();
    if fields.get("client_id").map(String::as_str) != Some(client.0)
        || fields.get("client_secret").map(String::as_str) != Some(client.1)
    {
        return fail(state, "OAuth client mismatch");
    }
    match fields.get("grant_type").map(String::as_str) {
        Some("authorization_code") => {
            let verifier = fields.get("code_verifier")?;
            if state.challenge.as_ref()
                != Some(&URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())))
                || expected_code
                    .is_some_and(|code| fields.get("code").map(String::as_str) != Some(code))
            {
                return fail(state, "PKCE mismatch");
            }
            *revoked = false;
        }
        Some("refresh_token") => {
            if *revoked {
                return Some(json_response(400, json!({"error":"invalid_grant"})));
            }
            if fields.get("refresh_token").map(String::as_str) != Some(expected_refresh) {
                return fail(state, "refresh mismatch");
            }
            state.refresh_count += 1;
        }
        _ => return fail(state, "OAuth grant mismatch"),
    }
    Some(json_response(200, token_body(state)))
}

fn dispatch(origin: &str, state: &mut State, request: Request) -> Option<Response> {
    let path = request.url.path().to_owned();
    let query: BTreeMap<String, String> = request
        .url
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let body: Value = serde_json::from_slice(&request.bytes).unwrap_or(Value::Null);
    if path == "/common/oauth2/v2.0/authorize"
        || (path == "/common/oauth2/v2.0/token" && request.method == "POST")
        || path.starts_with("/v1.0/")
    {
        graph_dispatch(origin, state, request, path, query, body)
    } else if path.starts_with("/gmail/v1/") || path == "/o/oauth2/v2/auth" || path == "/token" {
        gmail_dispatch(state, request, path, query, body)
    } else if path.starts_with("/api/") {
        cloud_dispatch(state, request, path, query, body)
    } else {
        fail(state, "unexpected provider path")
    }
}

struct State {
    gmail: GmailState,
    graph_revoked: bool,
    graph_expire_delta: bool,
    graph_expire_message: bool,
    graph: BTreeMap<String, Value>,
    attachments: BTreeMap<String, Vec<(Value, Vec<u8>)>>,
    cloud: BTreeMap<(i64, i64), Vec<Value>>,
    epoch: u64,
    next_draft: u64,
    send_count: usize,
    refresh_count: usize,
    drop_next_send: bool,
    challenge: Option<String>,
    errors: Vec<String>,
}

pub(crate) struct MailProvider {
    origin: String,
    state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    _directory: tempfile::TempDir,
    key_file: PathBuf,
}

impl MailProvider {
    pub(crate) fn start() -> Self {
        let directory = tempfile::Builder::new()
            .prefix("personal-hub-mail-peer-")
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let key_file = directory.path().join("synthetic-mail.key");
        fs::write(&key_file, [0x51; 32]).unwrap();
        fs::set_permissions(&key_file, fs::Permissions::from_mode(0o600)).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let origin = format!("http://{address}");
        let mut graph = BTreeMap::new();
        for (id, folder) in [("g1", "inbox"), ("g2", "inbox"), ("g3", "child")] {
            graph.insert(id.into(), graph_message(id, folder, &format!("Graph {id}")));
        }
        let attachment = json!({"@odata.type":"#microsoft.graph.fileAttachment","id":"ga1","name":"source.bin","contentType":"application/octet-stream","size":GRAPH_ATTACHMENT.len(),"isInline":false});
        let attachments =
            BTreeMap::from([("g1".into(), vec![(attachment, GRAPH_ATTACHMENT.to_vec())])]);
        let mut cloud = BTreeMap::new();
        cloud.insert(
            (11, 0),
            (1..=51).rev().map(|n| cloud_message(11, n, 0)).collect(),
        );
        cloud.insert((22, 0), vec![cloud_message(22, 1, 0)]);
        let state = Arc::new(Mutex::new(State {
            gmail: GmailState::new(),
            graph_revoked: false,
            graph_expire_delta: false,
            graph_expire_message: false,
            graph,
            attachments,
            cloud,
            epoch: 1,
            next_draft: 1,
            send_count: 0,
            refresh_count: 0,
            drop_next_send: false,
            challenge: None,
            errors: Vec::new(),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = stop.clone();
        let state_thread = state.clone();
        let origin_thread = origin.clone();
        let thread = thread::spawn(move || {
            for stream in listener.incoming() {
                if stop_thread.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(mut stream) = stream else {
                    break;
                };
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                stream
                    .set_write_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                if let Some(request) = read_request(&mut stream) {
                    let response =
                        dispatch(&origin_thread, &mut state_thread.lock().unwrap(), request);
                    if let Some(response) = response {
                        let _ = write_response(&mut stream, response);
                    }
                }
            }
        });
        Self {
            origin,
            state,
            stop,
            thread: Some(thread),
            _directory: directory,
            key_file,
        }
    }

    pub(crate) fn origin(&self) -> &str {
        &self.origin
    }

    pub(crate) fn key_file(&self) -> &std::path::Path {
        &self.key_file
    }

    pub(crate) fn configure(&self, command: &mut Command) {
        command
            .env("PERSONAL_HUB_MAIL_KEY_FILE", &self.key_file)
            .env("PERSONAL_HUB_MAIL_ALLOW_LOOPBACK_HTTP", "1")
            .env("PERSONAL_HUB_MAIL_GRAPH_CLIENT_ID", "isolated-client")
            .env(
                "PERSONAL_HUB_MAIL_GRAPH_CLIENT_SECRET",
                "isolated-client-secret",
            )
            .env("PERSONAL_HUB_MAIL_GRAPH_TENANT", "common")
            .env(
                "PERSONAL_HUB_MAIL_GRAPH_BASE",
                format!("{}/v1.0", self.origin),
            )
            .env("PERSONAL_HUB_MAIL_GRAPH_AUTH_ORIGIN", &self.origin)
            .env(
                "PERSONAL_HUB_MAIL_GRAPH_REDIRECT_URI",
                "http://127.0.0.1:5555/mail/oauth/callback",
            )
            .env("PERSONAL_HUB_MAIL_GMAIL_CLIENT_ID", "isolated-gmail-client")
            .env(
                "PERSONAL_HUB_MAIL_GMAIL_CLIENT_SECRET",
                "isolated-gmail-secret",
            )
            .env(
                "PERSONAL_HUB_MAIL_GMAIL_BASE",
                format!("{}/gmail/v1", self.origin),
            )
            .env("PERSONAL_HUB_MAIL_GMAIL_AUTH_ORIGIN", &self.origin)
            .env("PERSONAL_HUB_MAIL_GMAIL_TOKEN_ORIGIN", &self.origin)
            .env(
                "PERSONAL_HUB_MAIL_GMAIL_REDIRECT_URI",
                "http://127.0.0.1:5555/mail/oauth/callback",
            )
            .env_remove("PERSONAL_HUB_MAIL_HOSTED_WEBAPI_BASE")
            .env("PERSONAL_HUB_MAIL_CLOUD_ORIGINS", &self.origin)
            .env_remove("PERSONAL_HUB_MAIL_CLOUD_ATTACHMENT_BASE")
            .env_remove("PERSONAL_HUB_MAIL_CLOUD_ATTACHMENT_ORIGINS");
    }

    pub(crate) fn drop_next_send(&self) {
        self.state.lock().unwrap().drop_next_send = true;
    }

    pub(crate) fn gmail_history_response(&self, response: Value) {
        self.state.lock().unwrap().gmail.history_response = Some(response);
    }

    pub(crate) fn send_count(&self) -> usize {
        self.state.lock().unwrap().send_count
    }

    pub(crate) fn refresh_count(&self) -> usize {
        self.state.lock().unwrap().refresh_count
    }

    pub(crate) fn add_graph_message(&self, id: &str, subject: &str) {
        let mut state = self.state.lock().unwrap();
        state
            .graph
            .insert(id.into(), graph_message(id, "inbox", subject));
        state.epoch += 1;
    }

    pub(crate) fn set_graph_message_times(
        &self,
        id: &str,
        received: Option<&str>,
        sent: Option<&str>,
        outgoing: bool,
    ) {
        let mut state = self.state.lock().unwrap();
        let message = state.graph.get_mut(id).expect("synthetic message exists");
        message["receivedDateTime"] = json!(received);
        message["sentDateTime"] = json!(sent);
        if outgoing {
            message["from"]["emailAddress"]["address"] = json!("OUTLOOK@example.test");
        }
        state.epoch += 1;
    }

    pub(crate) fn gmail_expire_page(&self) {
        self.state.lock().unwrap().gmail.expire_page_once = true;
    }

    pub(crate) fn gmail_revoke_on_message(&self) {
        self.state.lock().unwrap().gmail.revoke_on_message = true;
    }

    pub(crate) fn graph_expire_message(&self) {
        self.state.lock().unwrap().graph_expire_message = true;
    }

    pub(crate) fn graph_revoke(&self) {
        self.state.lock().unwrap().graph_revoked = true;
    }

    pub(crate) fn graph_expire_delta(&self) {
        self.state.lock().unwrap().graph_expire_delta = true;
    }

    pub(crate) fn graph_delete(&self, id: &str) {
        let mut state = self.state.lock().unwrap();
        state.graph.remove(id);
        state.epoch += 1;
    }

    pub(crate) fn gmail_expire_history(&self) {
        self.state.lock().unwrap().gmail.expire_history = true;
    }

    pub(crate) fn gmail_delete(&self, id: &str) {
        let mut state = self.state.lock().unwrap();
        state.gmail.messages.remove(id);
        state.gmail.change(id);
    }

    pub(crate) fn gmail_labels(&self, id: &str, labels: Vec<&str>) {
        let mut state = self.state.lock().unwrap();
        state.gmail.messages.get_mut(id).unwrap()["labelIds"] = json!(labels);
        state.gmail.change(id);
    }

    pub(crate) fn gmail_last_sent(&self) -> Vec<u8> {
        self.state.lock().unwrap().gmail.last_sent.clone().unwrap()
    }

    pub(crate) fn assert_clean(&self) {
        assert!(
            self.state.lock().unwrap().errors.is_empty(),
            "isolated provider protocol violation"
        );
    }
}

impl Drop for MailProvider {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.origin.trim_start_matches("http://"));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
