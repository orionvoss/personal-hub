//! Microsoft Graph transport; authorization, reading and writes retain distinct boundaries.
use super::*;
use crate::modules::mail::config::{Config, GraphConfig};
use base64::{Engine, engine::general_purpose::STANDARD, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::{Client, Method, Url};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    time::{SystemTime, UNIX_EPOCH},
};

const SCOPES: &str = "offline_access User.Read Mail.ReadWrite Mail.Send";

pub(crate) struct Graph {
    client: Client,
    config: GraphConfig,
}

pub(crate) fn pkce() -> Result<(String, String)> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| ProviderError::new("mail_random_unavailable"))?;
    let verifier = URL_SAFE_NO_PAD.encode(bytes);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    Ok((verifier, challenge))
}

fn remote_id_token(raw: &Value, key: &str) -> Result<String> {
    let token = raw[key]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 32768 && !s.chars().any(char::is_control))
        .ok_or_else(|| ProviderError::new("mail_invalid_token_response"))?;
    Ok(token.to_owned())
}

/// Offline validation checks cursor shape; live requests additionally bind it to
/// the installation's configured Graph origin before attaching credentials.
pub(crate) fn valid_cursor_shape(folder_id: &str, link: &str) -> bool {
    let Ok(mut base) = Url::parse(link) else {
        return false;
    };
    let loopback = base
        .host_str()
        .and_then(|s| s.trim_matches(['[', ']']).parse::<std::net::IpAddr>().ok())
        .is_some_and(|ip| ip.is_loopback());
    if base.scheme() != "https" && !(base.scheme() == "http" && loopback && base.port().is_some()) {
        return false;
    }
    base.set_path("/v1.0");
    base.set_query(None);
    base.set_fragment(None);
    endpoint(
        &base,
        &["me", "mailFolders", folder_id, "messages", "delta"],
    )
    .is_ok_and(|expected| next_url(&base, link, &expected).is_ok())
}

fn array(raw: &Value) -> Result<&Vec<Value>> {
    raw["value"]
        .as_array()
        .ok_or_else(|| ProviderError::new("mail_invalid_remote_response"))
}

fn address(value: &Value) -> Option<Address> {
    let a = &value["emailAddress"];
    Some(Address {
        name: text(a, "name"),
        address: a["address"].as_str()?.to_owned(),
    })
}

fn addresses(value: &Value) -> Vec<Address> {
    value
        .as_array()
        .map(|v| v.iter().filter_map(address).collect())
        .unwrap_or_default()
}

fn parse_message(raw: Value, folder: Option<&str>) -> Result<RemoteMessage> {
    let id = remote_id(&raw, "id")?;
    let folder_id = raw["parentFolderId"]
        .as_str()
        .or(folder)
        .unwrap_or("")
        .to_owned();
    let content = text(&raw["body"], "content");
    let html = raw["body"]["contentType"]
        .as_str()
        .is_some_and(|s| s.eq_ignore_ascii_case("html"));
    Ok(RemoteMessage {
        id,
        folder_id,
        folder_ids: Vec::new(),
        thread_id: raw["conversationId"].as_str().map(str::to_owned),
        subject: text(&raw, "subject"),
        from: address(&raw["from"]),
        to: addresses(&raw["toRecipients"]),
        cc: addresses(&raw["ccRecipients"]),
        bcc: addresses(&raw["bccRecipients"]),
        reply_to: addresses(&raw["replyTo"]),
        received_at: raw["receivedDateTime"].as_str().map(str::to_owned),
        sent_at: raw["sentDateTime"].as_str().map(str::to_owned),
        is_read: raw["isRead"].as_bool().unwrap_or(false),
        is_draft: raw["isDraft"].as_bool().unwrap_or(false),
        remote_revision: raw["changeKey"].as_str().map(str::to_owned),
        body_text: if html { String::new() } else { content.clone() },
        body_html: if html { content } else { String::new() },
        raw,
        mime: None,
        attachments: Vec::new(),
    })
}

fn parse_attachment(mut raw: Value) -> Result<RemoteAttachment> {
    let remote_id = remote_id(&raw, "id")?;
    let reference_url = raw["sourceUrl"].as_str().map(str::to_owned);
    // contentBytes is duplicated binary transport, not metadata; actual bytes are fetched using $value.
    if let Some(object) = raw.as_object_mut() {
        object.remove("contentBytes");
    }
    Ok(RemoteAttachment {
        remote_id,
        name: text(&raw, "name"),
        content_type: text(&raw, "contentType"),
        byte_length: raw["size"].as_u64().unwrap_or(0),
        bytes: None,
        complete: false,
        reference_url,
        raw,
    })
}

fn draft_body(draft: &Draft) -> Value {
    let recipients = |addresses: &[Address]| -> Vec<Value> {
        addresses
            .iter()
            .map(|a| json!({"emailAddress":{"address":a.address,"name":a.name}}))
            .collect()
    };
    json!({"subject":draft.subject,"body":{"contentType":if draft.body_html.is_empty(){"Text"}else{"HTML"},"content":if draft.body_html.is_empty(){&draft.body_text}else{&draft.body_html}},"toRecipients":recipients(&draft.to),"ccRecipients":recipients(&draft.cc),"bccRecipients":recipients(&draft.bcc)})
}

impl Graph {
    pub(crate) fn new(config: &Config) -> Result<Self> {
        Ok(Self {
            client: config.client()?,
            config: config
                .graph
                .clone()
                .ok_or_else(|| ProviderError::new("mail_graph_not_configured"))?,
        })
    }

    fn url(&self, segments: &[&str]) -> Result<Url> {
        endpoint(&self.config.base, segments)
    }

    async fn json(
        &self,
        method: Method,
        url: Url,
        token: &str,
        body: Option<&Value>,
    ) -> Result<Value> {
        let write = method != Method::GET;
        http_send(
            &self.client,
            method,
            url,
            Some((token, true)),
            body,
            MAX_JSON_BYTES,
            true,
        )
        .await?
        .json(write)
    }

    pub(crate) fn authorization_url(&self, state: &str, challenge: &str) -> Result<String> {
        if state.is_empty()
            || state.len() > 512
            || state.chars().any(char::is_control)
            || challenge.len() != 43
            || !challenge
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(ProviderError::new("mail_invalid_oauth_request"));
        }
        let mut url = endpoint(
            &self.config.auth_origin,
            &[&self.config.tenant, "oauth2", "v2.0", "authorize"],
        )?;
        url.query_pairs_mut()
            .append_pair("client_id", &self.config.client_id)
            .append_pair("response_type", "code")
            .append_pair("redirect_uri", &self.config.redirect_uri)
            .append_pair("response_mode", "query")
            .append_pair("scope", SCOPES)
            .append_pair("state", state)
            .append_pair("code_challenge", challenge)
            .append_pair("code_challenge_method", "S256");
        Ok(url.into())
    }

    async fn token(
        &self,
        fields: &[(&str, &str)],
        previous_refresh: Option<&str>,
    ) -> Result<Tokens> {
        let url = endpoint(
            &self.config.auth_origin,
            &[&self.config.tenant, "oauth2", "v2.0", "token"],
        )?;
        // Query serialization supplies standards compliant form encoding without putting credentials in a request URL.
        let mut form = self.config.auth_origin.clone();
        {
            let mut pairs = form.query_pairs_mut();
            pairs
                .append_pair("client_id", &self.config.client_id)
                .append_pair("client_secret", &self.config.client_secret)
                .append_pair("scope", SCOPES);
            for (key, value) in fields {
                pairs.append_pair(key, value);
            }
        }
        let body = form.query().unwrap_or_default().to_owned();
        let response = http_receive(
            self.client
                .post(url)
                .header("Content-Type", "application/x-www-form-urlencoded")
                .body(body),
            128 * 1024,
            true,
        )
        .await?;
        let raw = response.json(true)?;
        let access_token = remote_id_token(&raw, "access_token")?;
        if !raw["token_type"]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case("bearer"))
        {
            return Err(ProviderError::new("mail_invalid_token_response"));
        }
        let refresh_token = match raw["refresh_token"].as_str() {
            Some(_) => remote_id_token(&raw, "refresh_token")?,
            None => previous_refresh
                .filter(|s| !s.is_empty())
                .ok_or_else(|| ProviderError::new("mail_refresh_token_missing"))?
                .to_owned(),
        };
        let expires = raw["expires_in"]
            .as_i64()
            .filter(|v| (1..=172800).contains(v))
            .ok_or_else(|| ProviderError::new("mail_invalid_token_response"))?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| ProviderError::new("mail_clock_invalid"))?
            .as_secs() as i64;
        Ok(Tokens {
            access_token,
            refresh_token,
            expires_at: now + expires,
        })
    }

    pub(crate) async fn exchange_code(&self, code: &str, verifier: &str) -> Result<Tokens> {
        if code.is_empty()
            || code.len() > 32768
            || !(43..=128).contains(&verifier.len())
            || !verifier
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~'))
        {
            return Err(ProviderError::new("mail_invalid_oauth_request"));
        }
        self.token(
            &[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", &self.config.redirect_uri),
                ("code_verifier", verifier),
            ],
            None,
        )
        .await
    }

    pub(crate) async fn refresh(&self, tokens: &Tokens) -> Result<Tokens> {
        if tokens.refresh_token.is_empty() || tokens.refresh_token.len() > 32768 {
            return Err(ProviderError::new("mail_authorization_required"));
        }
        self.token(
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", &tokens.refresh_token),
            ],
            Some(&tokens.refresh_token),
        )
        .await
    }

    pub(crate) async fn identity(&self, token: &str) -> Result<RemoteAccount> {
        let raw = self
            .json(Method::GET, self.url(&["me"])?, token, None)
            .await?;
        let address = raw["mail"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| raw["userPrincipalName"].as_str())
            .filter(|s| s.contains('@'))
            .ok_or_else(|| ProviderError::new("mail_invalid_remote_identity"))?
            .to_owned();
        Ok(RemoteAccount {
            id: remote_id(&raw, "id")?,
            address,
            name: text(&raw, "displayName"),
        })
    }

    pub(crate) async fn folders(&self, token: &str) -> Result<Vec<RemoteFolder>> {
        let mut queue = VecDeque::from([(None, self.url(&["me", "mailFolders"])?)]);
        let mut output = Vec::new();
        let mut seen = HashSet::new();
        let mut pages = 0;
        while let Some((parent, expected)) = queue.pop_front() {
            let mut url = expected.clone();
            url.query_pairs_mut()
                .append_pair("includeHiddenFolders", "true")
                .append_pair("$top", "100");
            let mut links = HashSet::new();
            loop {
                pages += 1;
                if pages > MAX_PAGES || !links.insert(url.as_str().to_owned()) {
                    return Err(ProviderError::new("mail_remote_page_limit"));
                }
                let raw = self.json(Method::GET, url, token, None).await?;
                for item in array(&raw)? {
                    let id = remote_id(item, "id")?;
                    if !seen.insert(id.clone()) || seen.len() > MAX_FOLDERS {
                        return Err(ProviderError::new("mail_remote_folder_limit"));
                    }
                    let count = item["childFolderCount"]
                        .as_u64()
                        .ok_or_else(|| ProviderError::new("mail_invalid_remote_response"))?;
                    if count > 0 {
                        queue.push_back((
                            Some(id.clone()),
                            self.url(&["me", "mailFolders", &id, "childFolders"])?,
                        ));
                    }
                    output.push(RemoteFolder {
                        id,
                        parent_id: parent.clone(),
                        name: text(item, "displayName"),
                    });
                }
                match raw["@odata.nextLink"].as_str() {
                    Some(next) => url = next_url(&self.config.base, next, &expected)?,
                    None => break,
                }
            }
        }
        Ok(output)
    }

    pub(crate) async fn delta(
        &self,
        token: &str,
        folder_id: &str,
        cursor: Option<&str>,
    ) -> Result<Delta> {
        let expected = self.url(&["me", "mailFolders", folder_id, "messages", "delta"])?;
        let mut url = match cursor {
            Some(cursor) => next_url(&self.config.base, cursor, &expected)?,
            None => {
                let mut u = expected.clone();
                u.query_pairs_mut()
                    .append_pair("$select", "id,parentFolderId,changeKey");
                u
            }
        };
        let mut changes: BTreeMap<String, Option<RemoteMessage>> = BTreeMap::new();
        let mut links = HashSet::new();
        let mut bytes = 0usize;
        for _ in 0..MAX_PAGES {
            if !links.insert(url.as_str().to_owned()) {
                return Err(ProviderError::new("mail_remote_pagination_stalled"));
            }
            let raw = self.json(Method::GET, url, token, None).await?;
            bytes = bytes.saturating_add(raw.to_string().len());
            if bytes > MAX_BATCH_BYTES {
                return Err(ProviderError::new("mail_remote_batch_limit"));
            }
            for item in array(&raw)? {
                let id = remote_id(item, "id")?;
                let message = if item.get("@removed").is_some() {
                    None
                } else {
                    Some(parse_message(item.clone(), Some(folder_id))?)
                };
                changes.insert(id, message);
                if changes.len() > MAX_MESSAGES {
                    return Err(ProviderError::new("mail_remote_message_limit"));
                }
            }
            match (
                raw["@odata.nextLink"].as_str(),
                raw["@odata.deltaLink"].as_str(),
            ) {
                (Some(next), None) => url = next_url(&self.config.base, next, &expected)?,
                (None, Some(cursor)) => {
                    let cursor = next_url(&self.config.base, cursor, &expected)?.to_string();
                    let mut messages = Vec::new();
                    let mut removed = Vec::new();
                    for (id, value) in changes {
                        match value {
                            Some(message) => messages.push(message),
                            None => removed.push(id),
                        }
                    }
                    return Ok(Delta {
                        messages,
                        removed,
                        cursor,
                    });
                }
                _ => return Err(ProviderError::new("mail_invalid_delta_response")),
            }
        }
        Err(ProviderError::new("mail_remote_page_limit"))
    }

    pub(crate) async fn message(&self, token: &str, id: &str) -> Result<RemoteMessage> {
        let raw = self
            .json(Method::GET, self.url(&["me", "messages", id])?, token, None)
            .await?;
        let mut message = parse_message(raw, None)?;
        if message.id != id {
            return Err(ProviderError::new("mail_remote_identity_mismatch"));
        }
        message.mime = Some(
            http_send(
                &self.client,
                Method::GET,
                self.url(&["me", "messages", id, "$value"])?,
                Some((token, true)),
                None,
                MAX_MIME_BYTES,
                true,
            )
            .await?
            .bytes,
        );
        let expected = self.url(&["me", "messages", id, "attachments"])?;
        let mut url = expected.clone();
        // Graph embeds file contentBytes in attachment JSON. One attachment per page
        // bounds that base64 expansion before fetching the canonical raw bytes.
        url.query_pairs_mut().append_pair("$top", "1");
        let mut seen = HashSet::new();
        let mut links = HashSet::new();
        for _ in 0..MAX_PAGES {
            if !links.insert(url.as_str().to_owned()) {
                return Err(ProviderError::new("mail_remote_pagination_stalled"));
            }
            let raw = http_send(
                &self.client,
                Method::GET,
                url,
                Some((token, true)),
                None,
                MAX_ATTACHMENT_BYTES * 2 + 64 * 1024,
                true,
            )
            .await?
            .json(false)?;
            for value in array(&raw)? {
                let mut attachment = parse_attachment(value.clone())?;
                if !seen.insert(attachment.remote_id.clone()) || seen.len() > MAX_REMOTE_ATTACHMENTS
                {
                    return Err(ProviderError::new("mail_remote_attachment_limit"));
                }
                match value["@odata.type"].as_str() {
                    Some("#microsoft.graph.fileAttachment" | "#microsoft.graph.itemAttachment") => {
                        let bytes = http_send(
                            &self.client,
                            Method::GET,
                            self.url(&[
                                "me",
                                "messages",
                                id,
                                "attachments",
                                &attachment.remote_id,
                                "$value",
                            ])?,
                            Some((token, true)),
                            None,
                            MAX_ATTACHMENT_BYTES,
                            true,
                        )
                        .await?
                        .bytes;
                        // Graph size includes metadata for itemAttachment; actual stored length is the downloaded blob.
                        attachment.byte_length = bytes.len() as u64;
                        attachment.bytes = Some(bytes);
                        attachment.complete = true;
                    }
                    Some("#microsoft.graph.referenceAttachment") => {}
                    _ => return Err(ProviderError::new("mail_unsupported_attachment")),
                }
                message.attachments.push(attachment);
                if message.byte_length() > MAX_MESSAGE_BYTES {
                    return Err(ProviderError::new("mail_remote_message_too_large"));
                }
            }
            match raw["@odata.nextLink"].as_str() {
                Some(next) => url = next_url(&self.config.base, next, &expected)?,
                None => return Ok(message),
            }
        }
        Err(ProviderError::new("mail_remote_page_limit"))
    }

    pub(crate) async fn create_draft(
        &self,
        token: &str,
        mode: DraftMode<'_>,
        draft: &Draft,
    ) -> Result<RemoteMessage> {
        draft.validate()?;
        let (url, body) = match mode {
            DraftMode::New => (self.url(&["me", "messages"])?, draft_body(draft)),
            DraftMode::Reply(id) => (self.url(&["me", "messages", id, "createReply"])?, json!({})),
            DraftMode::ReplyAll(id) => (
                self.url(&["me", "messages", id, "createReplyAll"])?,
                json!({}),
            ),
            DraftMode::Forward(id) => (
                self.url(&["me", "messages", id, "createForward"])?,
                json!({}),
            ),
        };
        let raw = self.json(Method::POST, url, token, Some(&body)).await?;
        parse_message(raw, None).map_err(ProviderError::uncertain)
    }

    pub(crate) async fn patch_draft(
        &self,
        token: &str,
        id: &str,
        draft: &Draft,
    ) -> Result<RemoteMessage> {
        draft.validate()?;
        let raw = self
            .json(
                Method::PATCH,
                self.url(&["me", "messages", id])?,
                token,
                Some(&draft_body(draft)),
            )
            .await?;
        let message = parse_message(raw, None).map_err(ProviderError::uncertain)?;
        if message.id != id {
            return Err(ProviderError::new("mail_remote_identity_mismatch").uncertain());
        }
        Ok(message)
    }

    pub(crate) async fn upload_attachment(
        &self,
        token: &str,
        id: &str,
        upload: &Upload,
    ) -> Result<RemoteAttachment> {
        if upload.bytes.len() > MAX_UPLOAD_BYTES
            || upload.name.is_empty()
            || upload.name.len() > 255
            || upload.name.chars().any(char::is_control)
            || upload.content_type.len() > 255
            || upload.content_type.chars().any(char::is_control)
        {
            return Err(ProviderError::new("mail_invalid_attachment"));
        }
        let body = json!({"@odata.type":"#microsoft.graph.fileAttachment","name":upload.name,"contentType":upload.content_type,"contentBytes":STANDARD.encode(&upload.bytes)});
        let raw = self
            .json(
                Method::POST,
                self.url(&["me", "messages", id, "attachments"])?,
                token,
                Some(&body),
            )
            .await?;
        parse_attachment(raw).map_err(ProviderError::uncertain)
    }

    pub(crate) async fn delete_attachment(
        &self,
        token: &str,
        id: &str,
        attachment_id: &str,
    ) -> Result<()> {
        http_send(
            &self.client,
            Method::DELETE,
            self.url(&["me", "messages", id, "attachments", attachment_id])?,
            Some((token, true)),
            None,
            MAX_JSON_BYTES,
            true,
        )
        .await?;
        Ok(())
    }

    pub(crate) async fn send(&self, token: &str, id: &str) -> Result<SendAccepted> {
        let response = http_send(
            &self.client,
            Method::POST,
            self.url(&["me", "messages", id, "send"])?,
            Some((token, true)),
            None,
            MAX_JSON_BYTES,
            true,
        )
        .await?;
        if response.status != 202 {
            return Err(ProviderError::new("mail_send_response_uncertain").uncertain());
        }
        Ok(SendAccepted {
            remote_ids: vec![id.to_owned()],
        })
    }

    pub(crate) async fn set_read(
        &self,
        token: &str,
        id: &str,
        is_read: bool,
    ) -> Result<RemoteMessage> {
        let raw = self
            .json(
                Method::PATCH,
                self.url(&["me", "messages", id])?,
                token,
                Some(&json!({"isRead":is_read})),
            )
            .await?;
        parse_message(raw, None).map_err(ProviderError::uncertain)
    }

    pub(crate) async fn move_message(
        &self,
        token: &str,
        id: &str,
        folder_id: &str,
    ) -> Result<RemoteMessage> {
        let raw = self
            .json(
                Method::POST,
                self.url(&["me", "messages", id, "move"])?,
                token,
                Some(&json!({"destinationId":folder_id})),
            )
            .await?;
        parse_message(raw, None).map_err(ProviderError::uncertain)
    }

    pub(crate) async fn delete(&self, token: &str, id: &str, permanent: bool) -> Result<()> {
        if permanent {
            http_send(
                &self.client,
                Method::POST,
                self.url(&["me", "messages", id, "permanentDelete"])?,
                Some((token, true)),
                None,
                MAX_JSON_BYTES,
                true,
            )
            .await?;
        } else {
            self.move_message(token, id, "deleteditems").await?;
        }
        Ok(())
    }
}
