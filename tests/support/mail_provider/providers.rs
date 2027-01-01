//! Controlled Gmail and Microsoft Graph read-only protocol responders.
use super::{
    Request, Response, State, bytes_response, fail, json_response, oauth_authorize, oauth_token,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(crate) const GMAIL_ATTACHMENT: &[u8] = b"gmail attachment actual bytes\0\xff";
pub(crate) const GRAPH_ATTACHMENT: &[u8] = b"graph attachment: actual isolated bytes\0\xff";
pub(crate) const GRAPH_MIME: &[u8] = b"From: sender@example.test\r\nTo: outlook@example.test\r\nSubject: Isolated source MIME\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nOriginal MIME bytes.\r\n";
pub(super) const PREVIEW_PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jG1sAAAAASUVORK5CYII=";
pub(super) const PREVIEW_HTML: &str = r#"<p style="color: navy; position: fixed">Graph complete body</p>
<a href="https://mail-preview-fixture.test/article">Fixture article</a>
<img src="cid:preview%40example.test" alt="Inline fixture">
<img src="https://mail-preview-fixture.test/remote.png" alt="Opt-in fixture">
<img src="http://mail-preview-fixture.test/insecure.png" alt="Insecure fixture">
<script>untrusted()</script><form><p>Hidden form fixture</p></form>"#;

fn preview_mime() -> Vec<u8> {
    format!(
        "From: sender@example.test\r\nTo: outlook@example.test\r\nSubject: Preview fixture\r\n\
         MIME-Version: 1.0\r\nContent-Type: multipart/related; boundary=previewfixture\r\n\r\n\
         --previewfixture\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{PREVIEW_HTML}\r\n\
         --previewfixture\r\nContent-Type: image/png\r\nContent-Disposition: inline; filename=pixel.png\r\n\
         Content-ID: <preview@example.test>\r\nContent-Transfer-Encoding: base64\r\n\r\n\
         {PREVIEW_PNG}\r\n--previewfixture--\r\n"
    ).into_bytes()
}

pub(super) struct GmailState {
    pub(super) messages: BTreeMap<String, Value>,
    pub(super) history: Vec<(u64, String)>,
    pub(super) epoch: u64,
    pub(super) revoked: bool,
    pub(super) expire_history: bool,
    pub(super) history_response: Option<Value>,
    pub(super) expire_page_once: bool,
    pub(super) revoke_on_message: bool,
    pub(super) fail_messages: BTreeMap<String, u16>,
}

impl GmailState {
    pub(super) fn new() -> Self {
        let mut messages = BTreeMap::new();
        for n in 1..=5 {
            let id = format!("gm{n}");
            let mime = super::fixture_mime(
                "gmail@example.test",
                &format!("Gmail {n} — 合成邮件"),
                &format!("{id}@example.test"),
                &format!("Gmail complete body {n}\n真实附件字节验证（模拟）"),
                &[("gmail-source.bin", GMAIL_ATTACHMENT)],
            );
            messages.insert(
                id.clone(),
                gmail_message(&id, &mime, vec!["INBOX", "UNREAD", "Label_work"], 1),
            );
        }
        Self {
            messages,
            history: vec![],
            epoch: 1,
            revoked: false,
            expire_history: false,
            history_response: None,
            expire_page_once: false,
            revoke_on_message: false,
            fail_messages: BTreeMap::new(),
        }
    }

    pub(super) fn change(&mut self, id: &str) {
        self.epoch += 1;
        if let Some(value) = self.messages.get_mut(id) {
            value["historyId"] = json!(self.epoch.to_string());
        }
        self.history.push((self.epoch, id.into()));
    }
}

fn gmail_message(id: &str, mime: &[u8], labels: Vec<&str>, epoch: u64) -> Value {
    json!({"id":id,"threadId":"thread-one","labelIds":labels,"historyId":epoch.to_string(),"internalDate":"1794268800000","sizeEstimate":mime.len(),"raw":URL_SAFE_NO_PAD.encode(mime)})
}

pub(super) fn gmail_dispatch(
    state: &mut State,
    request: Request,
    path: String,
    query: BTreeMap<String, String>,
) -> Option<Response> {
    if path == "/o/oauth2/v2/auth" {
        if query.get("scope").map(String::as_str)
            != Some("https://www.googleapis.com/auth/gmail.readonly")
            || query.get("access_type").map(String::as_str) != Some("offline")
        {
            return fail(state, "Gmail OAuth parameters mismatch");
        }
        return oauth_authorize(state, &query, "isolated-gmail-code");
    }
    if path == "/token" {
        let mut revoked = state.gmail.revoked;
        let response = oauth_token(
            state,
            &request,
            ("isolated-gmail-client", "isolated-gmail-secret"),
            Some("isolated-gmail-code"),
            "isolated-gmail-refresh",
            &mut revoked,
            |_| json!({"access_token":"isolated-gmail-access","refresh_token":"isolated-gmail-refresh","token_type":"Bearer","expires_in":1,"scope":"https://www.googleapis.com/auth/gmail.readonly"}),
        );
        state.gmail.revoked = revoked;
        return response;
    }
    if state.gmail.revoked {
        return Some(json_response(401, json!({"error":"revoked"})));
    }
    if request.headers.get("authorization").map(String::as_str)
        != Some("Bearer isolated-gmail-access")
    {
        return fail(state, "Gmail bearer missing");
    }
    if request.method != "GET" {
        return fail(state, "Gmail resource write attempted");
    }
    let endpoint = path.strip_prefix("/gmail/v1/users/me/")?;
    if endpoint == "profile" {
        return Some(json_response(
            200,
            json!({"emailAddress":"gmail@example.test","historyId":state.gmail.epoch.to_string()}),
        ));
    }
    if endpoint == "labels" {
        return Some(json_response(
            200,
            json!({"labels":(["INBOX","SENT","DRAFT","TRASH","SPAM","UNREAD","Label_work","Label_personal"].iter().map(|id| {
                let name = match *id {
                    "Label_work" => "项目",
                    "Label_personal" => "项目/Sent",
                    _ => id,
                };
                json!({"id":id,"name":name,"type":if id.starts_with("Label_"){"user"}else{"system"}})
            }).collect::<Vec<_>>())}),
        ));
    }
    if endpoint == "messages" && request.method == "GET" {
        if query.contains_key("pageToken") && state.gmail.expire_page_once {
            state.gmail.expire_page_once = false;
            return Some(json_response(
                401,
                json!({"error":"expired mid-pagination"}),
            ));
        }
        if query.get("includeSpamTrash").map(String::as_str) != Some("true") {
            return fail(state, "Gmail full sync omits spam/trash");
        }
        let offset = query
            .get("pageToken")
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0);
        let all: Vec<_> = state
            .gmail
            .messages
            .keys()
            .map(|id| json!({"id":id,"threadId":"thread-one"}))
            .collect();
        let mut raw =
            json!({"messages":all.iter().skip(offset).take(2).cloned().collect::<Vec<_>>()});
        if offset + 2 < all.len() {
            raw["nextPageToken"] = json!((offset + 2).to_string());
        }
        return Some(json_response(200, raw));
    }
    if endpoint == "history" {
        if let Some(response) = state.gmail.history_response.take() {
            return Some(json_response(200, response));
        }
        if state.gmail.expire_history {
            state.gmail.expire_history = false;
            return Some(json_response(404, json!({"error":"history expired"})));
        }
        let start = query.get("startHistoryId")?.parse::<u64>().ok()?;
        let offset = query
            .get("pageToken")
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0);
        let all: Vec<_> = state
            .gmail
            .history
            .iter()
            .filter(|(n, _)| *n > start)
            .map(|(n, id)| json!({"id":n.to_string(),"messages":[{"id":id}],"labelsAdded":[{"message":{"id":id},"labelIds":["Label_work"]}]}))
            .collect();
        let mut raw = json!({"history":all.iter().skip(offset).take(2).cloned().collect::<Vec<_>>(),"historyId":state.gmail.epoch.to_string()});
        if offset + 2 < all.len() {
            raw["nextPageToken"] = json!((offset + 2).to_string());
        }
        return Some(json_response(200, raw));
    }
    if let Some(id) = endpoint.strip_prefix("messages/") {
        let (id, action) = id.split_once('/').unwrap_or((id, ""));
        if !state.gmail.messages.contains_key(id) {
            return Some(json_response(404, json!({"error":"not found"})));
        }
        if request.method == "GET" && action.is_empty() {
            if state.gmail.revoke_on_message {
                state.gmail.revoke_on_message = false;
                state.gmail.revoked = true;
                return Some(json_response(401, json!({"error":"revoked mid-read"})));
            }
            if let Some(&status) = state.gmail.fail_messages.get(id) {
                return Some(json_response(status, json!({"error":"simulated failure"})));
            }
            if query.get("format").map(String::as_str) != Some("raw") {
                return fail(state, "Gmail raw required");
            }
            return Some(json_response(200, state.gmail.messages[id].clone()));
        }
    }
    fail(state, "unsupported Gmail path")
}

pub(super) fn graph_message(id: &str, folder: &str, subject: &str) -> Value {
    json!({"id":id,"parentFolderId":folder,"changeKey":"r1","subject":subject,"from":{"emailAddress":{"address":"sender@example.test","name":"Source sender"}},"toRecipients":[{"emailAddress":{"address":"outlook@example.test","name":"Owner"}}],"ccRecipients":[],"replyTo":[{"emailAddress":{"address":"reply@example.test","name":"Reply target"}}],"receivedDateTime":"2026-11-10T01:00:00Z","sentDateTime":"2026-11-10T00:59:00Z","isRead":false,"isDraft":false,"hasAttachments":id=="g1","body":{"contentType":"HTML","content":"<p>Graph complete body</p><script>untrusted()</script>"}})
}

pub(super) fn graph_dispatch(
    origin: &str,
    state: &mut State,
    request: Request,
    path: String,
    query: BTreeMap<String, String>,
) -> Option<Response> {
    if path == "/common/oauth2/v2.0/authorize" {
        if query.get("scope").map(String::as_str) != Some("offline_access User.Read Mail.Read") {
            return fail(state, "Graph OAuth scope mismatch");
        }
        return oauth_authorize(state, &query, "isolated-code");
    }
    if path == "/common/oauth2/v2.0/token" && request.method == "POST" {
        let mut revoked = state.graph_revoked;
        let response = oauth_token(
            state,
            &request,
            ("isolated-client", "isolated-client-secret"),
            None,
            "isolated-refresh",
            &mut revoked,
            |state| {
                let expires = if state.refresh_count == 0 { 1 } else { 3600 };
                json!({"token_type":"Bearer","access_token":"isolated-graph-access","refresh_token":"isolated-refresh","expires_in":expires})
            },
        );
        state.graph_revoked = revoked;
        return response;
    }
    if path.starts_with("/v1.0/") {
        if request.method != "GET" {
            return fail(state, "Graph resource write attempted");
        }
        if state.graph_revoked {
            return Some(json_response(401, json!({"error":"revoked"})));
        }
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
        if let Some(name) = path.strip_prefix("/v1.0/me/mailFolders/")
            && query.get("$select").map(String::as_str) == Some("id")
        {
            let id = match name {
                "inbox" | "drafts" => name,
                "sentitems" => "sent",
                "deleteditems" | "junkemail" | "archive" => {
                    return Some(json_response(404, json!({})));
                }
                _ => return fail(state, "unknown Graph well-known folder"),
            };
            return Some(json_response(200, json!({"id":id})));
        }
        if path.ends_with("/messages/delta") {
            if query.contains_key("$deltatoken") && state.graph_expire_delta {
                state.graph_expire_delta = false;
                return Some(json_response(
                    410,
                    json!({"error":{"code":"SyncStateNotFound"}}),
                ));
            }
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
                ("GET", None) => {
                    if state.graph_expire_message {
                        state.graph_expire_message = false;
                        return Some(json_response(401, json!({"error":"expired mid-read"})));
                    }
                    if let Some(&status) = state.graph_fail_messages.get(id) {
                        return Some(json_response(
                            status,
                            json!({"error":{"code":"SimulatedFailure"}}),
                        ));
                    }
                    return Some(json_response(200, state.graph[id].clone()));
                }
                ("GET", Some("$value")) => {
                    let bytes = if id == "preview-planning" {
                        preview_mime()
                    } else {
                        GRAPH_MIME.to_vec()
                    };
                    return Some(bytes_response("message/rfc822", bytes));
                }
                ("GET", Some("attachments")) => {
                    let attachment_id = parts.next();
                    if id == "huge-file" && attachment_id.is_some() {
                        return fail(state, "oversized Graph file must not be downloaded");
                    }
                    if attachment_id.is_none()
                        && query
                            .get("$select")
                            .is_none_or(|s| !s.contains("size") || s.contains("contentBytes"))
                    {
                        return fail(state, "Graph attachment list must request metadata only");
                    }
                    let raw = parts.next() == Some("$value");
                    let list = state.attachments.entry(id.into()).or_default();
                    match (request.method.as_str(), attachment_id, raw) {
                        ("GET", None, _) => {
                            return Some(json_response(
                                200,
                                json!({"value":list.iter().map(|(v,_)|v.clone()).collect::<Vec<_>>()}),
                            ));
                        }
                        ("GET", Some("ref"), false) if id == "cloud-file" => {
                            let mut detail = list[0].0.clone();
                            detail["sourceUrl"] = json!("https://example.test/share/file");
                            return Some(json_response(200, detail));
                        }
                        ("GET", Some(aid), true) => {
                            return list.iter().find(|(v, _)| v["id"] == aid).map(|(_, b)| {
                                bytes_response("application/octet-stream", b.clone())
                            });
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        return fail(state, "unsupported Graph path");
    }
    fail(state, "unexpected provider path")
}
