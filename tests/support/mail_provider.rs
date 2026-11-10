//! An isolated HTTP peer implementing the pinned Graph/cloud-mail main paths.
//! It is compiled only into tests; every account, credential and message is synthetic.
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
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

pub(crate) const GRAPH_ATTACHMENT: &[u8] = b"graph attachment: actual isolated bytes\0\xff";
pub(crate) const GRAPH_MIME:&[u8]=b"From: sender@example.test\r\nTo: outlook@example.test\r\nSubject: Isolated source MIME\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nOriginal MIME bytes.\r\n";
pub(crate) const CLOUD_PASSWORD: &str = "isolated-cloud-login-password";

struct State {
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
            .env("PERSONAL_HUB_MAIL_CLOUD_ORIGINS", &self.origin)
            .env_remove("PERSONAL_HUB_MAIL_CLOUD_ATTACHMENT_BASE")
            .env_remove("PERSONAL_HUB_MAIL_CLOUD_ATTACHMENT_ORIGINS");
    }
    pub(crate) fn drop_next_send(&self) {
        self.state.lock().unwrap().drop_next_send = true;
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
fn graph_message(id: &str, folder: &str, subject: &str) -> Value {
    json!({"id":id,"parentFolderId":folder,"changeKey":"r1","subject":subject,"from":{"emailAddress":{"address":"sender@example.test","name":"Source sender"}},"toRecipients":[{"emailAddress":{"address":"outlook@example.test","name":"Owner"}}],"ccRecipients":[],"replyTo":[{"emailAddress":{"address":"reply@example.test","name":"Reply target"}}],"receivedDateTime":"2026-11-10T01:00:00Z","sentDateTime":"2026-11-10T00:59:00Z","isRead":false,"isDraft":false,"hasAttachments":id=="g1","body":{"contentType":"HTML","content":"<p>Graph complete body</p><script>untrusted()</script>"}})
}
fn cloud_bytes(account: i64) -> Vec<u8> {
    format!("Cloud {account}: saved attachment bytes\0").into_bytes()
}
fn cloud_message(account: i64, id: i64, kind: i64) -> Value {
    let attachments = if id == 1 {
        vec![
            json!({"attId":1,"emailId":id,"accountId":account,"key":format!("attachments/{account}-1.bin"),"filename":"cloud.bin","mimeType":"application/octet-stream","size":cloud_bytes(account).len(),"type":0,"contentId":null}),
        ]
    } else {
        vec![]
    };
    json!({"emailId":id,"accountId":account,"userId":1,"type":kind,"isDel":0,"name":"Cloud source","sendEmail":"source@example.test","recipient":"[{\"address\":\"cloud@example.test\",\"name\":\"Owner\"}]","toEmail":"cloud@example.test","toName":"Owner","subject":format!("Cloud {account} #{id}"),"text":format!("Complete plain text {account}/{id}"),"content":"<p>Cloud HTML</p>","cc":"[]","bcc":"[]","unread":0,"createTime":"2026-11-10 01:02:03","attList":attachments})
}
fn fail(state: &mut State, code: &str) -> Option<Response> {
    state.errors.push(code.to_owned());
    Some(json_response(
        400,
        json!({"error":"isolated_protocol_mismatch"}),
    ))
}

fn dispatch(origin: &str, state: &mut State, request: Request) -> Option<Response> {
    let path = request.url.path().to_owned();
    let query: BTreeMap<String, String> = request
        .url
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let body: Value = serde_json::from_slice(&request.bytes).unwrap_or(Value::Null);
    if path == "/common/oauth2/v2.0/authorize" {
        if query.get("code_challenge_method").map(String::as_str) != Some("S256") {
            return fail(state, "PKCE missing");
        }
        state.challenge = query.get("code_challenge").cloned();
        let mut location = reqwest::Url::parse(query.get("redirect_uri")?).ok()?;
        location
            .query_pairs_mut()
            .append_pair("code", "isolated-code")
            .append_pair("state", query.get("state")?);
        return Some(Response {
            status: 302,
            content_type: "text/plain",
            headers: vec![("Location", location.into())],
            bytes: vec![],
        });
    }
    if path == "/common/oauth2/v2.0/token" && request.method == "POST" {
        let form = reqwest::Url::parse(&format!(
            "http://peer.invalid/?{}",
            String::from_utf8_lossy(&request.bytes)
        ))
        .ok()?;
        let fields: BTreeMap<_, _> = form
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        if fields.get("client_id").map(String::as_str) != Some("isolated-client")
            || fields.get("client_secret").map(String::as_str) != Some("isolated-client-secret")
        {
            return fail(state, "OAuth client mismatch");
        }
        match fields.get("grant_type").map(String::as_str) {
            Some("authorization_code") => {
                let verifier = fields.get("code_verifier")?;
                if state.challenge.as_ref()
                    != Some(&URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())))
                {
                    return fail(state, "PKCE verifier mismatch");
                }
            }
            Some("refresh_token") => {
                if fields.get("refresh_token").map(String::as_str) != Some("isolated-refresh") {
                    return fail(state, "refresh mismatch");
                }
                state.refresh_count += 1;
            }
            _ => return fail(state, "OAuth grant mismatch"),
        }
        return Some(json_response(
            200,
            json!({"token_type":"Bearer","access_token":"isolated-graph-access","refresh_token":"isolated-refresh","expires_in":if state.refresh_count==0{1}else{3600}}),
        ));
    }
    if path.starts_with("/v1.0/") {
        if request.headers.get("authorization").map(String::as_str)
            != Some("Bearer isolated-graph-access")
            || !request
                .headers
                .get("prefer")
                .is_some_and(|v| v.contains("IdType=\"ImmutableId\""))
        {
            return fail(state, "Graph identity headers missing");
        }
        if path == "/v1.0/me" {
            return Some(json_response(
                200,
                json!({"id":"graph-owner","mail":"outlook@example.test","displayName":"Isolated Outlook"}),
            ));
        }
        if path == "/v1.0/me/mailFolders" {
            return Some(json_response(
                200,
                json!({"value":[{"id":"inbox","displayName":"Inbox","childFolderCount":1},{"id":"sent","displayName":"Sent","childFolderCount":0},{"id":"drafts","displayName":"Drafts","childFolderCount":0}]}),
            ));
        }
        if path == "/v1.0/me/mailFolders/inbox/childFolders" {
            return Some(json_response(
                200,
                json!({"value":[{"id":"child","displayName":"Nested folder","childFolderCount":0}]}),
            ));
        }
        if path.ends_with("/messages/delta") {
            let folder = path
                .strip_prefix("/v1.0/me/mailFolders/")
                .or_else(|| path.strip_prefix("/v1.0/me/mailfolders/"))?
                .trim_end_matches("/messages/delta");
            let values: Vec<_> = state
                .graph
                .values()
                .filter(|m| m["parentFolderId"] == folder)
                .cloned()
                .collect();
            let stable = query
                .get("$deltatoken")
                .is_some_and(|s| s == &state.epoch.to_string());
            let final_link = format!(
                "{origin}/v1.0/me/mailFolders/{folder}/messages/delta?$deltatoken={}",
                state.epoch
            );
            if stable {
                return Some(json_response(
                    200,
                    json!({"value":[],"@odata.deltaLink":final_link}),
                ));
            }
            if folder == "inbox" && values.len() > 1 && !query.contains_key("$skiptoken") {
                return Some(json_response(
                    200,
                    json!({"value":[values[0].clone()],"@odata.nextLink":format!("{origin}/v1.0/me/mailFolders/{folder}/messages/delta?$skiptoken=second")}),
                ));
            }
            let values = if query.contains_key("$skiptoken") {
                values.into_iter().skip(1).collect::<Vec<_>>()
            } else {
                values
            };
            return Some(json_response(
                200,
                json!({"value":values,"@odata.deltaLink":final_link}),
            ));
        }
        if path == "/v1.0/me/messages" && request.method == "POST" {
            let id = format!("draft{}", state.next_draft);
            state.next_draft += 1;
            let mut message = graph_message(&id, "drafts", "");
            message["isDraft"] = json!(true);
            if let Some(fields) = body.as_object() {
                for (k, v) in fields {
                    message[k] = v.clone();
                }
            }
            state.graph.insert(id, message.clone());
            state.epoch += 1;
            return Some(json_response(201, message));
        }
        if let Some(tail) = path.strip_prefix("/v1.0/me/messages/") {
            let mut parts = tail.split('/');
            let id = parts.next()?;
            let action = parts.next();
            if !state.graph.contains_key(id) {
                return Some(json_response(
                    404,
                    json!({"error":{"code":"ErrorItemNotFound"}}),
                ));
            }
            match (request.method.as_str(), action) {
                ("GET", None) => return Some(json_response(200, state.graph[id].clone())),
                ("GET", Some("$value")) => {
                    return Some(bytes_response("message/rfc822", GRAPH_MIME.to_vec()));
                }
                ("PATCH", None) => {
                    let message = state.graph.get_mut(id).unwrap();
                    if let Some(fields) = body.as_object() {
                        for (k, v) in fields {
                            message[k] = v.clone();
                        }
                    }
                    let revision = message["changeKey"]
                        .as_str()
                        .unwrap()
                        .trim_start_matches('r')
                        .parse::<u64>()
                        .unwrap()
                        + 1;
                    message["changeKey"] = json!(format!("r{revision}"));
                    state.epoch += 1;
                    return Some(json_response(200, message.clone()));
                }
                (_, Some("attachments")) => {
                    let attachment_id = parts.next();
                    let raw = parts.next() == Some("$value");
                    let list = state.attachments.entry(id.into()).or_default();
                    match (request.method.as_str(), attachment_id, raw) {
                        ("GET", None, _) => {
                            return Some(json_response(
                                200,
                                json!({"value":list.iter().map(|(v,_)|v.clone()).collect::<Vec<_>>()}),
                            ));
                        }
                        ("GET", Some(aid), true) => {
                            return list.iter().find(|(v, _)| v["id"] == aid).map(|(_, b)| {
                                bytes_response("application/octet-stream", b.clone())
                            });
                        }
                        ("POST", None, _) => {
                            let bytes = STANDARD.decode(body["contentBytes"].as_str()?).ok()?;
                            let mut metadata = body;
                            metadata.as_object_mut()?.remove("contentBytes");
                            metadata["id"] = json!(format!("upload{}", list.len() + 1));
                            metadata["size"] = json!(bytes.len());
                            list.push((metadata.clone(), bytes));
                            return Some(json_response(201, metadata));
                        }
                        ("DELETE", Some(aid), _) => {
                            list.retain(|(v, _)| v["id"] != aid);
                            return Some(Response {
                                status: 204,
                                content_type: "text/plain",
                                headers: vec![],
                                bytes: vec![],
                            });
                        }
                        _ => {}
                    }
                }
                ("POST", Some("send")) => {
                    state.send_count += 1;
                    let message = state.graph.get_mut(id).unwrap();
                    message["isDraft"] = json!(false);
                    message["parentFolderId"] = json!("sent");
                    state.epoch += 1;
                    if std::mem::take(&mut state.drop_next_send) {
                        return None;
                    }
                    return Some(Response {
                        status: 202,
                        content_type: "text/plain",
                        headers: vec![],
                        bytes: vec![],
                    });
                }
                ("POST", Some("move")) => {
                    let message = state.graph.get_mut(id).unwrap();
                    message["parentFolderId"] = body["destinationId"].clone();
                    state.epoch += 1;
                    return Some(json_response(201, message.clone()));
                }
                ("POST", Some("createReply" | "createReplyAll" | "createForward")) => {
                    let new_id = format!("draft{}", state.next_draft);
                    state.next_draft += 1;
                    let mut message = state.graph[id].clone();
                    message["id"] = json!(new_id);
                    message["parentFolderId"] = json!("drafts");
                    message["isDraft"] = json!(true);
                    message["toRecipients"] = json!([{"emailAddress":{"address":"reply@example.test","name":"Reply target"}}]);
                    state.graph.insert(new_id, message.clone());
                    return Some(json_response(201, message));
                }
                _ => {}
            }
        }
        return fail(state, "unsupported Graph path");
    }
    if path == "/api/login" {
        if body["password"] != CLOUD_PASSWORD {
            return Some(json_response(
                200,
                json!({"code":401,"message":"Synthetic login denied"}),
            ));
        }
        return Some(json_response(
            200,
            json!({"code":200,"data":{"token":"isolated-cloud-token"}}),
        ));
    }
    if path.starts_with("/api/") {
        if request.headers.get("authorization").map(String::as_str) != Some("isolated-cloud-token")
        {
            return fail(state, "cloud raw JWT missing");
        }
        let data = match (request.method.as_str(), path.as_str()) {
            ("GET", "/api/account/list") => {
                json!([{"accountId":11,"sort":2,"email":"first@example.test","name":"First"},{"accountId":22,"sort":1,"email":"second@example.test","name":"Second"}])
            }
            ("GET", "/api/email/list") => {
                if query.get("allReceive").map(String::as_str) != Some("0")
                    || query.get("timeSort").map(String::as_str) != Some("0")
                {
                    return fail(state, "cloud account isolation/paging missing");
                }
                let account = query.get("accountId")?.parse::<i64>().ok()?;
                let kind = query.get("type")?.parse::<i64>().ok()?;
                let cursor = query
                    .get("emailId")
                    .and_then(|s| s.parse::<i64>().ok())
                    .unwrap_or(i64::MAX);
                let list = state
                    .cloud
                    .get(&(account, kind))
                    .cloned()
                    .unwrap_or_default();
                let page: Vec<_> = list
                    .iter()
                    .filter(|m| m["emailId"].as_i64().unwrap() < cursor)
                    .take(50)
                    .cloned()
                    .collect();
                json!({"list":page,"total":list.len(),"latestEmail":list.first().cloned().unwrap_or_else(||json!({"emailId":0,"accountId":account,"userId":1}))})
            }
            ("POST", "/api/email/send") => {
                state.send_count += 1;
                let account = body["accountId"].as_i64()?;
                let id = 1000 + state.send_count as i64;
                let mut message = cloud_message(account, id, 1);
                message["subject"] = body["subject"].clone();
                message["text"] = body["text"].clone();
                state
                    .cloud
                    .entry((account, 1))
                    .or_default()
                    .insert(0, message.clone());
                if std::mem::take(&mut state.drop_next_send) {
                    return None;
                }
                json!([message])
            }
            ("PUT", "/api/email/read") => {
                let ids = body["emailIds"].as_array()?;
                for list in state.cloud.values_mut() {
                    for m in list {
                        if ids.contains(&m["emailId"]) {
                            m["unread"] = json!(1);
                        }
                    }
                }
                Value::Null
            }
            ("DELETE", "/api/email/delete") => {
                let id = query.get("emailIds")?.parse::<i64>().ok()?;
                for list in state.cloud.values_mut() {
                    list.retain(|m| m["emailId"] != id);
                }
                Value::Null
            }
            _ if path.starts_with("/api/oss/attachments/") => {
                let key = path.trim_start_matches("/api/oss/attachments/");
                let account = key.split('-').next()?.parse::<i64>().ok()?;
                return Some(bytes_response(
                    "application/octet-stream",
                    cloud_bytes(account),
                ));
            }
            _ => return fail(state, "unsupported cloud path"),
        };
        return Some(json_response(200, json!({"code":200,"data":data})));
    }
    fail(state, "unexpected provider path")
}
