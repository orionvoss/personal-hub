use super::{
    GRAPH_ATTACHMENT,
    cloud::cloud_message,
    dispatch,
    graph::graph_message,
    http::{read_request, write_response},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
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
pub(super) struct State {
    pub(super) gmail: super::gmail::GmailState,
    pub(super) graph_revoked: bool,
    pub(super) graph_expire_delta: bool,
    pub(super) graph_expire_message: bool,
    pub(super) graph: BTreeMap<String, Value>,
    pub(super) attachments: BTreeMap<String, Vec<(Value, Vec<u8>)>>,
    pub(super) cloud: BTreeMap<(i64, i64), Vec<Value>>,
    pub(super) epoch: u64,
    pub(super) next_draft: u64,
    pub(super) send_count: usize,
    pub(super) refresh_count: usize,
    pub(super) drop_next_send: bool,
    pub(super) challenge: Option<String>,
    pub(super) errors: Vec<String>,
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
            gmail: super::gmail::GmailState::new(),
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
        message["receivedDateTime"] = serde_json::json!(received);
        message["sentDateTime"] = serde_json::json!(sent);
        if outgoing {
            message["from"]["emailAddress"]["address"] = serde_json::json!("OUTLOOK@example.test");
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
