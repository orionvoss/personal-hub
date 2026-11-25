//! Controlled cloud-mail, Gmail and Microsoft Graph protocol responders.
use super::{
    Request, Response, State, bytes_response, fail, json_response, oauth_authorize, oauth_token,
};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(crate) const CLOUD_PASSWORD: &str = "isolated-cloud-login-password";
pub(crate) const GMAIL_ATTACHMENT: &[u8] = b"gmail attachment actual bytes\0\xff";
pub(crate) const GRAPH_ATTACHMENT: &[u8] = b"graph attachment: actual isolated bytes\0\xff";
pub(crate) const GRAPH_MIME: &[u8] = b"From: sender@example.test\r\nTo: outlook@example.test\r\nSubject: Isolated source MIME\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nOriginal MIME bytes.\r\n";

fn cloud_bytes(account: i64) -> Vec<u8> {
    format!("Cloud {account}: saved attachment bytes\0").into_bytes()
}

pub(super) fn cloud_message(account: i64, id: i64, kind: i64) -> Value {
    let attachments = if id == 1 {
        vec![
            json!({"attId":1,"emailId":id,"accountId":account,"key":format!("attachments/{account}-1.bin"),"filename":"cloud.bin","mimeType":"application/octet-stream","size":cloud_bytes(account).len(),"type":0,"contentId":null}),
        ]
    } else {
        vec![]
    };
    json!({"emailId":id,"accountId":account,"userId":1,"type":kind,"isDel":0,"name":"Cloud source","sendEmail":"source@example.test","recipient":"[{\"address\":\"cloud@example.test\",\"name\":\"Owner\"}]","toEmail":"cloud@example.test","toName":"Owner","subject":format!("Cloud {account} #{id}"),"text":format!("Complete plain text {account}/{id}"),"content":"<p>Cloud HTML</p>","cc":"[]","bcc":"[]","unread":0,"createTime":"2026-11-10 01:02:03","attList":attachments})
}

pub(super) fn cloud_dispatch(
    state: &mut State,
    request: Request,
    path: String,
    query: BTreeMap<String, String>,
    body: Value,
) -> Option<Response> {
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
                gmail_message(&id, &mime, vec!["INBOX", "UNREAD", "Label_work"], 1),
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

fn gmail_message(id: &str, mime: &[u8], labels: Vec<&str>, epoch: u64) -> Value {
    json!({"id":id,"threadId":"thread-one","labelIds":labels,"historyId":epoch.to_string(),"internalDate":"1794268800000","sizeEstimate":mime.len(),"raw":URL_SAFE_NO_PAD.encode(mime)})
}

pub(super) fn gmail_dispatch(
    state: &mut State,
    request: Request,
    path: String,
    query: BTreeMap<String, String>,
    body: Value,
) -> Option<Response> {
    if path == "/o/oauth2/v2/auth" {
        if query.get("scope").map(String::as_str)
            != Some("https://www.googleapis.com/auth/gmail.modify")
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
            |_| json!({"access_token":"isolated-gmail-access","refresh_token":"isolated-gmail-refresh","token_type":"Bearer","expires_in":1,"scope":"https://www.googleapis.com/auth/gmail.modify"}),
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
        let mut value = gmail_message(&id, &mime, vec!["DRAFT"], state.gmail.epoch + 1);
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

pub(super) fn graph_message(id: &str, folder: &str, subject: &str) -> Value {
    json!({"id":id,"parentFolderId":folder,"changeKey":"r1","subject":subject,"from":{"emailAddress":{"address":"sender@example.test","name":"Source sender"}},"toRecipients":[{"emailAddress":{"address":"outlook@example.test","name":"Owner"}}],"ccRecipients":[],"replyTo":[{"emailAddress":{"address":"reply@example.test","name":"Reply target"}}],"receivedDateTime":"2026-11-10T01:00:00Z","sentDateTime":"2026-11-10T00:59:00Z","isRead":false,"isDraft":false,"hasAttachments":id=="g1","body":{"contentType":"HTML","content":"<p>Graph complete body</p><script>untrusted()</script>"}})
}

pub(super) fn graph_dispatch(
    origin: &str,
    state: &mut State,
    request: Request,
    path: String,
    query: BTreeMap<String, String>,
    body: Value,
) -> Option<Response> {
    if path == "/common/oauth2/v2.0/authorize" {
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
                ("GET", None) => {
                    if state.graph_expire_message {
                        state.graph_expire_message = false;
                        return Some(json_response(401, json!({"error":"expired mid-read"})));
                    }
                    return Some(json_response(200, state.graph[id].clone()));
                }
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
    fail(state, "unexpected provider path")
}
