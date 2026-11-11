//! Controlled Gmail REST/OAuth peer. All addresses and bytes are synthetic.
use super::{
    Request, Response, State,
    http::{fail, json_response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
pub(crate) const GMAIL_ATTACHMENT: &[u8] = b"gmail attachment actual bytes\0\xff";
pub(super) struct GmailState {
    pub(super) messages: BTreeMap<String, Value>,
    pub(super) drafts: BTreeMap<String, String>,
    pub(super) history: Vec<(u64, String)>,
    pub(super) epoch: u64,
    pub(super) next: u64,
    pub(super) revoked: bool,
    pub(super) expire_history: bool,
    pub(super) history_response: Option<Value>,
    pub(super) last_sent: Option<Vec<u8>>,
    pub(super) expire_page_once: bool,
    pub(super) revoke_on_message: bool,
}
impl GmailState {
    pub(super) fn new() -> Self {
        let mut messages = BTreeMap::new();
        for n in 1..=5 {
            let id = format!("gm{n}");
            let mime = mail_builder::MessageBuilder::new()
                .from(("Synthetic sender", "sender@example.test"))
                .to(("Gmail owner", "gmail@example.test"))
                .reply_to(("Reply target", "reply@example.test"))
                .subject(format!("Gmail {n} — 合成邮件"))
                .message_id(format!("{id}@example.test"))
                .text_body(format!("Gmail complete body {n}\n真实附件字节验证（模拟）"))
                .attachment(
                    "application/octet-stream",
                    "gmail-source.bin",
                    GMAIL_ATTACHMENT,
                )
                .write_to_vec()
                .unwrap();
            messages.insert(
                id.clone(),
                message(&id, &mime, vec!["INBOX", "UNREAD", "Label_work"], 1),
            );
        }
        Self {
            messages,
            drafts: BTreeMap::new(),
            history: vec![],
            epoch: 1,
            next: 1,
            revoked: false,
            expire_history: false,
            history_response: None,
            last_sent: None,
            expire_page_once: false,
            revoke_on_message: false,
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
fn message(id: &str, mime: &[u8], labels: Vec<&str>, epoch: u64) -> Value {
    json!({"id":id,"threadId":"thread-one","labelIds":labels,"historyId":epoch.to_string(),"internalDate":"1794268800000","sizeEstimate":mime.len(),"raw":URL_SAFE_NO_PAD.encode(mime)})
}
pub(super) fn dispatch(
    state: &mut State,
    request: Request,
    path: String,
    query: BTreeMap<String, String>,
    body: Value,
) -> Option<Response> {
    if path == "/o/oauth2/v2/auth" {
        if query.get("code_challenge_method").map(String::as_str) != Some("S256")
            || query.get("scope").map(String::as_str)
                != Some("https://www.googleapis.com/auth/gmail.modify")
            || query.get("access_type").map(String::as_str) != Some("offline")
        {
            return fail(state, "Gmail OAuth parameters mismatch");
        }
        state.challenge = query.get("code_challenge").cloned();
        let mut location = reqwest::Url::parse(query.get("redirect_uri")?).ok()?;
        location
            .query_pairs_mut()
            .append_pair("code", "isolated-gmail-code")
            .append_pair("state", query.get("state")?);
        return Some(Response {
            status: 302,
            content_type: "text/plain",
            headers: vec![("Location", location.into())],
            bytes: vec![],
        });
    }
    if path == "/token" {
        let form = reqwest::Url::parse(&format!(
            "http://peer.invalid/?{}",
            String::from_utf8_lossy(&request.bytes)
        ))
        .ok()?;
        let fields: BTreeMap<_, _> = form.query_pairs().into_owned().collect();
        if fields.get("client_id").map(String::as_str) != Some("isolated-gmail-client")
            || fields.get("client_secret").map(String::as_str) != Some("isolated-gmail-secret")
        {
            return fail(state, "Gmail OAuth client mismatch");
        }
        match fields.get("grant_type").map(String::as_str) {
            Some("authorization_code") => {
                let verifier = fields.get("code_verifier")?;
                if state.challenge.as_ref()
                    != Some(&URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())))
                    || fields.get("code").map(String::as_str) != Some("isolated-gmail-code")
                {
                    return fail(state, "Gmail PKCE mismatch");
                }
                state.gmail.revoked = false;
            }
            Some("refresh_token") => {
                if state.gmail.revoked {
                    return Some(json_response(400, json!({"error":"invalid_grant"})));
                }
                if fields.get("refresh_token").map(String::as_str) != Some("isolated-gmail-refresh")
                {
                    return fail(state, "Gmail refresh mismatch");
                }
                state.refresh_count += 1;
            }
            _ => return fail(state, "Gmail grant mismatch"),
        }
        return Some(json_response(
            200,
            json!({"access_token":"isolated-gmail-access","refresh_token":"isolated-gmail-refresh","token_type":"Bearer","expires_in":1,"scope":"https://www.googleapis.com/auth/gmail.modify"}),
        ));
    }
    if state.gmail.revoked {
        return Some(json_response(401, json!({"error":"revoked"})));
    }
    if request.headers.get("authorization").map(String::as_str)
        != Some("Bearer isolated-gmail-access")
    {
        return fail(state, "Gmail bearer missing");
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
            json!({"labels":(["INBOX","SENT","DRAFT","TRASH","SPAM","UNREAD","Label_work","Label_personal"].iter().map(|id|json!({"id":id,"name":id,"type":if id.starts_with("Label_"){"user"}else{"system"}})).collect::<Vec<_>>())}),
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
        let all:Vec<_>=state.gmail.history.iter().filter(|(n,_)|*n>start).map(|(n,id)|json!({"id":n.to_string(),"messages":[{"id":id}],"labelsAdded":[{"message":{"id":id},"labelIds":["Label_work"]}]})).collect();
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
            if query.get("format").map(String::as_str) != Some("raw") {
                return fail(state, "Gmail raw required");
            }
            return Some(json_response(200, state.gmail.messages[id].clone()));
        }
        let labels = state.gmail.messages.get_mut(id)?["labelIds"].as_array_mut()?;
        match action {
            "modify" => {
                for value in body["removeLabelIds"].as_array()? {
                    labels.retain(|label| label != value);
                }
                for value in body["addLabelIds"].as_array()? {
                    if !labels.contains(value) {
                        labels.push(value.clone());
                    }
                }
            }
            "trash" => {
                labels.retain(|v| v != "INBOX");
                if !labels.contains(&json!("TRASH")) {
                    labels.push(json!("TRASH"));
                }
            }
            "untrash" => labels.retain(|v| v != "TRASH"),
            _ => return fail(state, "Gmail message action mismatch"),
        }
        state.gmail.change(id);
        return Some(json_response(200, state.gmail.messages[id].clone()));
    }
    if endpoint == "drafts/send" && request.method == "POST" {
        let draft = body["id"].as_str()?;
        let Some(old) = state.gmail.drafts.remove(draft) else {
            return Some(json_response(404, json!({})));
        };
        let mut sent = state.gmail.messages.remove(&old)?;
        state.gmail.change(&old);
        let id = format!("gmail-sent-{}", state.gmail.next);
        state.gmail.next += 1;
        sent["id"] = json!(id);
        sent["labelIds"] = json!(["SENT"]);
        sent["historyId"] = json!((state.gmail.epoch + 1).to_string());
        state.gmail.last_sent = Some(URL_SAFE_NO_PAD.decode(sent["raw"].as_str()?).ok()?);
        state.gmail.messages.insert(id.clone(), sent.clone());
        state.gmail.change(&id);
        state.send_count += 1;
        if state.drop_next_send {
            state.drop_next_send = false;
            return None;
        }
        return Some(json_response(200, sent));
    }
    if endpoint == "drafts" && request.method == "POST"
        || endpoint.starts_with("drafts/") && request.method == "PUT"
    {
        let mime = URL_SAFE_NO_PAD
            .decode(body["message"]["raw"].as_str()?)
            .ok()?;
        let parsed = mail_parser::MessageParser::default().parse(&mime)?;
        if parsed.from()?.first()?.address() != Some("gmail@example.test") {
            return fail(state, "Gmail From mismatch");
        }
        let draft = if request.method == "PUT" {
            let id = endpoint.strip_prefix("drafts/")?.to_owned();
            let Some(old) = state.gmail.drafts.remove(&id) else {
                return Some(json_response(404, json!({})));
            };
            state.gmail.messages.remove(&old);
            state.gmail.change(&old);
            id
        } else {
            format!("gmail-draft-{}", state.gmail.next)
        };
        let id = format!("gmail-draft-message-{}", state.gmail.next);
        state.gmail.next += 1;
        let mut value = message(&id, &mime, vec!["DRAFT"], state.gmail.epoch + 1);
        if let Some(thread) = body["message"]["threadId"].as_str() {
            value["threadId"] = json!(thread);
        }
        state.gmail.messages.insert(id.clone(), value);
        state.gmail.change(&id);
        state.gmail.drafts.insert(draft.clone(), id.clone());
        return Some(json_response(200, json!({"id":draft,"message":{"id":id}})));
    }
    if let Some(id) = endpoint.strip_prefix("drafts/")
        && request.method == "GET"
    {
        return Some(match state.gmail.drafts.get(id) {
            Some(message) => json_response(200, json!({"id":id,"message":{"id":message}})),
            None => json_response(404, json!({})),
        });
    }
    fail(state, "unexpected Gmail path")
}
