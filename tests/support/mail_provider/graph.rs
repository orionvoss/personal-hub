use super::{
    Request, Response, State,
    http::{bytes_response, fail, json_response},
};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub(crate) const GRAPH_ATTACHMENT: &[u8] = b"graph attachment: actual isolated bytes\0\xff";
pub(crate) const GRAPH_MIME:&[u8]=b"From: sender@example.test\r\nTo: outlook@example.test\r\nSubject: Isolated source MIME\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nOriginal MIME bytes.\r\n";
pub(super) fn graph_message(id: &str, folder: &str, subject: &str) -> Value {
    json!({"id":id,"parentFolderId":folder,"changeKey":"r1","subject":subject,"from":{"emailAddress":{"address":"sender@example.test","name":"Source sender"}},"toRecipients":[{"emailAddress":{"address":"outlook@example.test","name":"Owner"}}],"ccRecipients":[],"replyTo":[{"emailAddress":{"address":"reply@example.test","name":"Reply target"}}],"receivedDateTime":"2026-11-10T01:00:00Z","sentDateTime":"2026-11-10T00:59:00Z","isRead":false,"isDraft":false,"hasAttachments":id=="g1","body":{"contentType":"HTML","content":"<p>Graph complete body</p><script>untrusted()</script>"}})
}
pub(super) fn dispatch(
    origin: &str,
    state: &mut State,
    request: Request,
    path: String,
    query: BTreeMap<String, String>,
    body: Value,
) -> Option<Response> {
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
                state.graph_revoked = false;
                let verifier = fields.get("code_verifier")?;
                if state.challenge.as_ref()
                    != Some(&URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())))
                {
                    return fail(state, "PKCE verifier mismatch");
                }
            }
            Some("refresh_token") => {
                if state.graph_revoked {
                    return Some(json_response(400, json!({"error":"invalid_grant"})));
                }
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
