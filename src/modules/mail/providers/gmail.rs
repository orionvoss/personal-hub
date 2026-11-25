//! Gmail v1: OAuth, label-aware synchronization and explicit remote writes.
use super::{mime, *};
use crate::modules::mail::config::{Config, GmailConfig};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::{Client, Method, Url};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub(crate) const ALL_MAIL: &str = "ALL_MAIL";
const SCOPE: &str = "https://www.googleapis.com/auth/gmail.modify";
// IDs, never complete MIME messages, are held during a round. Explicit limits fail closed.
const MAX_IDS: usize = 100_000;
const MAX_LIST_PAGES: usize = 2000;

pub(crate) struct Gmail {
    client: Client,
    config: GmailConfig,
}

pub(crate) struct Changes {
    pub(crate) ids: BTreeSet<String>,
    pub(crate) cursor: String,
    pub(crate) full: bool,
}

pub(crate) struct RemoteDraft {
    pub(crate) id: String,
    pub(crate) message: RemoteMessage,
}

pub(crate) fn valid_history_id(value: &str) -> bool {
    !value.is_empty() && value.len() <= 40 && value.bytes().all(|b| b.is_ascii_digit())
}

fn history_id(raw: &Value) -> Result<String> {
    let value = remote_id(raw, "historyId")?;
    if !valid_history_id(&value) {
        return Err(ProviderError::new("mail_invalid_history_id"));
    }
    Ok(value)
}

fn page_token(raw: &Value) -> Result<Option<String>> {
    match raw.get("nextPageToken") {
        None => Ok(None),
        Some(Value::String(s))
            if !s.is_empty() && s.len() <= 16384 && !s.chars().any(char::is_control) =>
        {
            Ok(Some(s.clone()))
        }
        _ => Err(ProviderError::new("mail_invalid_remote_response")),
    }
}

impl Gmail {
    pub(crate) fn new(config: &Config) -> Result<Self> {
        Ok(Self {
            client: config.client()?,
            config: config
                .gmail
                .clone()
                .ok_or_else(|| ProviderError::new("mail_gmail_not_configured"))?,
        })
    }

    fn url(&self, segments: &[&str]) -> Result<Url> {
        let base = endpoint(&self.config.base, &["users", "me"])?;
        endpoint(&base, segments)
    }

    async fn json(
        &self,
        method: Method,
        url: Url,
        token: &str,
        body: Option<&Value>,
        limit: usize,
    ) -> Result<Value> {
        let write = method != Method::GET;
        http_send(
            &self.client,
            method,
            url,
            Some((token, true)),
            body,
            limit,
            false,
        )
        .await?
        .json(write)
    }

    async fn get(&self, token: &str, segments: &[&str]) -> Result<Value> {
        self.json(
            Method::GET,
            self.url(segments)?,
            token,
            None,
            MAX_JSON_BYTES,
        )
        .await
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
        let mut url = endpoint(&self.config.auth_origin, &["o", "oauth2", "v2", "auth"])?;
        url.query_pairs_mut()
            .append_pair("client_id", &self.config.client_id)
            .append_pair("redirect_uri", &self.config.redirect_uri)
            .append_pair("response_type", "code")
            .append_pair("scope", SCOPE)
            .append_pair("access_type", "offline")
            .append_pair("prompt", "consent")
            .append_pair("state", state)
            .append_pair("code_challenge", challenge)
            .append_pair("code_challenge_method", "S256");
        Ok(url.into())
    }

    async fn token(&self, fields: &[(&str, &str)], previous: Option<&str>) -> Result<Tokens> {
        let url = endpoint(&self.config.token_origin, &["token"])?;
        let mut encoded = self.config.token_origin.clone();
        {
            let mut pairs = encoded.query_pairs_mut();
            pairs
                .append_pair("client_id", &self.config.client_id)
                .append_pair("client_secret", &self.config.client_secret);
            for (key, value) in fields {
                pairs.append_pair(key, value);
            }
        }
        let request = self
            .client
            .post(url)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(encoded.query().unwrap_or_default().to_owned());
        let raw = http_receive(request, 128 * 1024, false)
            .await
            .map_err(|e| {
                if matches!(e.code, "mail_remote_rejected" | "mail_remote_forbidden") {
                    ProviderError::new("mail_authorization_required")
                } else {
                    e
                }
            })?
            .json(false)?;
        let valid = |key: &str| {
            raw[key]
                .as_str()
                .filter(|v| !v.is_empty() && v.len() <= 32768 && !v.chars().any(char::is_control))
                .map(str::to_owned)
        };
        let access_token = valid("access_token")
            .ok_or_else(|| ProviderError::new("mail_invalid_token_response"))?;
        let refresh_token = valid("refresh_token")
            .or_else(|| previous.filter(|v| !v.is_empty()).map(str::to_owned))
            .ok_or_else(|| ProviderError::new("mail_refresh_token_missing"))?;
        if !raw["token_type"]
            .as_str()
            .is_some_and(|v| v.eq_ignore_ascii_case("bearer"))
            || raw["scope"].as_str().is_some_and(|scopes| {
                !scopes
                    .split_whitespace()
                    .any(|s| s == SCOPE || s == "https://mail.google.com/")
            })
        {
            return Err(ProviderError::new("mail_required_permission_missing"));
        }
        let expires = raw["expires_in"]
            .as_i64()
            .filter(|n| (1..=172800).contains(n))
            .ok_or_else(|| ProviderError::new("mail_invalid_token_response"))?;
        Ok(Tokens {
            access_token,
            refresh_token,
            expires_at: crate::modules::mail::oauth::now() + expires,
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
        let raw = self.get(token, &["profile"]).await?;
        let address = remote_id(&raw, "emailAddress")?;
        if !address.contains('@') {
            return Err(ProviderError::new("mail_invalid_remote_identity"));
        }
        Ok(RemoteAccount {
            id: address.to_ascii_lowercase(),
            address,
            name: String::new(),
        })
    }

    pub(crate) async fn folders(&self, token: &str) -> Result<Vec<RemoteFolder>> {
        let raw = self.get(token, &["labels"]).await?;
        let labels = raw["labels"]
            .as_array()
            .ok_or_else(|| ProviderError::new("mail_invalid_remote_response"))?;
        if labels.len() > 10_000 {
            return Err(ProviderError::new("mail_remote_folder_limit"));
        }
        let mut seen = BTreeSet::new();
        let mut result = vec![RemoteFolder {
            id: ALL_MAIL.into(),
            parent_id: None,
            name: "所有邮件（归档）".into(),
        }];
        for label in labels {
            let id = remote_id(label, "id")?;
            if !seen.insert(id.clone()) || id == ALL_MAIL {
                return Err(ProviderError::new("mail_invalid_remote_response"));
            }
            result.push(RemoteFolder {
                id,
                parent_id: None,
                name: remote_id(label, "name")?,
            });
        }
        Ok(result)
    }

    async fn history(&self, token: &str, start: &str) -> Result<Changes> {
        if !valid_history_id(start) {
            return Err(ProviderError::new("mail_invalid_cursor"));
        }
        let mut ids = BTreeSet::new();
        let mut pages = BTreeSet::new();
        let mut next: Option<String> = None;
        let mut bytes = 0usize;
        for _ in 0..MAX_LIST_PAGES {
            let mut url = self.url(&["history"])?;
            url.query_pairs_mut()
                .append_pair("startHistoryId", start)
                .append_pair("maxResults", "500");
            if let Some(page) = &next {
                url.query_pairs_mut().append_pair("pageToken", page);
            }
            let raw = self
                .json(Method::GET, url, token, None, MAX_JSON_BYTES)
                .await?;
            bytes = bytes.saturating_add(raw.to_string().len());
            if bytes > MAX_BATCH_BYTES {
                return Err(ProviderError::new("mail_remote_batch_limit"));
            }
            if let Some(history) = raw.get("history") {
                for record in history
                    .as_array()
                    .ok_or_else(|| ProviderError::new("mail_invalid_remote_response"))?
                {
                    if !record.is_object() {
                        return Err(ProviderError::new("mail_invalid_remote_response"));
                    }
                    if let Some(messages) = record.get("messages") {
                        let messages = messages
                            .as_array()
                            .ok_or_else(|| ProviderError::new("mail_invalid_remote_response"))?;
                        for message in messages {
                            ids.insert(remote_id(message, "id")?);
                        }
                    }
                    for kind in [
                        "messagesAdded",
                        "messagesDeleted",
                        "labelsAdded",
                        "labelsRemoved",
                    ] {
                        if let Some(messages) = record.get(kind) {
                            let messages = messages.as_array().ok_or_else(|| {
                                ProviderError::new("mail_invalid_remote_response")
                            })?;
                            for entry in messages {
                                ids.insert(remote_id(&entry["message"], "id")?);
                            }
                        }
                    }
                    if ids.len() > MAX_IDS {
                        return Err(ProviderError::new("mail_remote_message_limit"));
                    }
                }
            }
            next = page_token(&raw)?;
            if let Some(page) = &next {
                if !pages.insert(page.clone()) {
                    return Err(ProviderError::new("mail_remote_pagination_stalled"));
                }
            } else {
                return Ok(Changes {
                    ids,
                    cursor: history_id(&raw)?,
                    full: false,
                });
            }
        }
        Err(ProviderError::new("mail_remote_page_limit"))
    }

    pub(crate) async fn changes(&self, token: &str, cursor: Option<&str>) -> Result<Changes> {
        if let Some(cursor) = cursor {
            match self.history(token, cursor).await {
                Ok(changes) => return Ok(changes),
                Err(e) if e.code == "mail_remote_not_found" => {}
                Err(e) => return Err(e),
            }
        }
        // Capture the history baseline before traversing the full mailbox, then catch up.
        let baseline = history_id(&self.get(token, &["profile"]).await?)?;
        let mut ids = BTreeSet::new();
        let mut next: Option<String> = None;
        let mut pages = BTreeSet::new();
        let mut bytes = 0usize;
        for _ in 0..MAX_LIST_PAGES {
            let mut url = self.url(&["messages"])?;
            url.query_pairs_mut()
                .append_pair("includeSpamTrash", "true")
                .append_pair("maxResults", "500");
            if let Some(page) = &next {
                url.query_pairs_mut().append_pair("pageToken", page);
            }
            let raw = self
                .json(Method::GET, url, token, None, MAX_JSON_BYTES)
                .await?;
            bytes = bytes.saturating_add(raw.to_string().len());
            if bytes > MAX_BATCH_BYTES {
                return Err(ProviderError::new("mail_remote_batch_limit"));
            }
            if let Some(messages) = raw.get("messages") {
                for message in messages
                    .as_array()
                    .ok_or_else(|| ProviderError::new("mail_invalid_remote_response"))?
                {
                    ids.insert(remote_id(message, "id")?);
                    if ids.len() > MAX_IDS {
                        return Err(ProviderError::new("mail_remote_message_limit"));
                    }
                }
            }
            next = page_token(&raw)?;
            if let Some(page) = &next {
                if !pages.insert(page.clone()) {
                    return Err(ProviderError::new("mail_remote_pagination_stalled"));
                }
            } else {
                let tail = self.history(token, &baseline).await?;
                ids.extend(tail.ids);
                if ids.len() > MAX_IDS {
                    return Err(ProviderError::new("mail_remote_message_limit"));
                }
                return Ok(Changes {
                    ids,
                    cursor: tail.cursor,
                    full: true,
                });
            }
        }
        Err(ProviderError::new("mail_remote_page_limit"))
    }

    pub(crate) async fn message(&self, token: &str, id: &str) -> Result<RemoteMessage> {
        let mut url = self.url(&["messages", id])?;
        url.query_pairs_mut().append_pair("format", "raw");
        let mut raw = self
            .json(
                Method::GET,
                url,
                token,
                None,
                MAX_MIME_BYTES * 4 / 3 + 1024 * 1024,
            )
            .await?;
        if remote_id(&raw, "id")? != id {
            return Err(ProviderError::new("mail_remote_identity_mismatch"));
        }
        let encoded = raw["raw"]
            .as_str()
            .ok_or_else(|| ProviderError::new("mail_invalid_remote_response"))?;
        let mime_bytes = URL_SAFE_NO_PAD
            .decode(encoded.trim_end_matches('='))
            .map_err(|_| ProviderError::new("mail_invalid_mime_encoding"))?;
        if mime_bytes.len() > MAX_MIME_BYTES {
            return Err(ProviderError::new("mail_remote_content_too_large"));
        }
        // MIME is stored once as exact bytes, not again as an expanded base64 string.
        raw.as_object_mut()
            .ok_or_else(|| ProviderError::new("mail_invalid_remote_response"))?
            .remove("raw");
        let empty_labels = Vec::new();
        let labels = match raw.get("labelIds") {
            None => &empty_labels,
            Some(value) => value
                .as_array()
                .ok_or_else(|| ProviderError::new("mail_invalid_remote_response"))?,
        };
        let mut folders = BTreeSet::new();
        for label in labels {
            let label = label
                .as_str()
                .filter(|s| !s.is_empty() && s.len() <= 2048 && !s.chars().any(char::is_control))
                .ok_or_else(|| ProviderError::new("mail_invalid_remote_response"))?;
            folders.insert(label.to_owned());
        }
        let sent = folders.contains("SENT");
        let is_read = !folders.contains("UNREAD");
        let is_draft = folders.contains("DRAFT");
        if !folders.contains("TRASH") && !folders.contains("SPAM") {
            folders.insert(ALL_MAIL.into());
        }
        let received = raw["internalDate"]
            .as_str()
            .and_then(|s| s.parse::<i64>().ok())
            .and_then(chrono::DateTime::from_timestamp_millis)
            .map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
            .ok_or_else(|| ProviderError::new("mail_invalid_remote_date"))?;
        let mut message = RemoteMessage {
            id: id.into(),
            folder_id: ALL_MAIL.into(),
            folder_ids: folders.into_iter().collect(),
            thread_id: Some(remote_id(&raw, "threadId")?),
            subject: String::new(),
            from: None,
            to: vec![],
            cc: vec![],
            bcc: vec![],
            reply_to: vec![],
            received_at: Some(received.clone()),
            sent_at: sent.then_some(received),
            is_read,
            is_draft,
            remote_revision: Some(history_id(&raw)?),
            body_text: String::new(),
            body_html: String::new(),
            raw,
            mime: None,
            attachments: vec![],
        };
        mime::hydrate(&mime_bytes, &mut message)?;
        if message.byte_length() > MAX_MESSAGE_BYTES {
            return Err(ProviderError::new("mail_remote_message_too_large"));
        }
        Ok(message)
    }

    pub(crate) async fn draft(&self, token: &str, id: &str) -> Result<RemoteDraft> {
        let raw = self.get(token, &["drafts", id]).await?;
        if remote_id(&raw, "id")? != id {
            return Err(ProviderError::new("mail_remote_identity_mismatch"));
        }
        let message = self
            .message(token, &remote_id(&raw["message"], "id")?)
            .await?;
        if !message.is_draft {
            return Err(ProviderError::new("mail_source_changed"));
        }
        Ok(RemoteDraft {
            id: id.into(),
            message,
        })
    }

    pub(crate) async fn save_draft(
        &self,
        token: &str,
        id: Option<&str>,
        from: &Address,
        mode: DraftMode<'_>,
        draft: &Draft,
    ) -> Result<RemoteDraft> {
        draft.validate()?;
        let source = match mode {
            DraftMode::Reply(id) | DraftMode::ReplyAll(id) => Some(self.message(token, id).await?),
            DraftMode::New | DraftMode::Forward(_) => None,
        };
        let reply = source
            .as_ref()
            .and_then(|s| s.mime.as_ref())
            .map(|bytes| mime::reply_headers(bytes))
            .transpose()?;
        let raw_mime = mime::build(draft, from, reply.as_ref(), true)?;
        let mut message = json!({"raw":URL_SAFE_NO_PAD.encode(raw_mime)});
        if let Some(source) = source.as_ref()
            && mail_parser::thread_name(&source.subject) == mail_parser::thread_name(&draft.subject)
            && let Some(thread) = &source.thread_id
        {
            message["threadId"] = json!(thread);
        }
        let (method, url) = match id {
            Some(id) => (Method::PUT, self.url(&["drafts", id])?),
            None => (Method::POST, self.url(&["drafts"])?),
        };
        let raw = self
            .json(
                method,
                url,
                token,
                Some(&json!({"message":message})),
                MAX_JSON_BYTES,
            )
            .await?;
        let remote = remote_id(&raw, "id").map_err(ProviderError::uncertain)?;
        self.draft(token, &remote)
            .await
            .map_err(ProviderError::uncertain)
    }

    pub(crate) async fn send(&self, token: &str, id: &str) -> Result<SendAccepted> {
        let raw = self
            .json(
                Method::POST,
                self.url(&["drafts", "send"])?,
                token,
                Some(&json!({"id":id})),
                MAX_JSON_BYTES,
            )
            .await?;
        Ok(SendAccepted {
            remote_ids: vec![remote_id(&raw, "id").map_err(ProviderError::uncertain)?],
        })
    }

    async fn labels(&self, token: &str, id: &str, add: &[&str], remove: &[&str]) -> Result<()> {
        self.json(
            Method::POST,
            self.url(&["messages", id, "modify"])?,
            token,
            Some(&json!({"addLabelIds":add,"removeLabelIds":remove})),
            MAX_JSON_BYTES,
        )
        .await?;
        Ok(())
    }

    pub(crate) async fn set_read(&self, token: &str, id: &str, read: bool) -> Result<()> {
        if read {
            self.labels(token, id, &[], &["UNREAD"]).await
        } else {
            self.labels(token, id, &["UNREAD"], &[]).await
        }
    }

    pub(crate) async fn move_message(&self, token: &str, id: &str, target: &str) -> Result<()> {
        match target {
            ALL_MAIL => self.labels(token, id, &[], &["INBOX"]).await,
            "TRASH" => self.trash(token, id).await,
            "INBOX" => {
                if self
                    .message(token, id)
                    .await?
                    .folder_ids
                    .iter()
                    .any(|label| label == "TRASH")
                {
                    self.json(
                        Method::POST,
                        self.url(&["messages", id, "untrash"])?,
                        token,
                        None,
                        MAX_JSON_BYTES,
                    )
                    .await?;
                }
                self.labels(token, id, &["INBOX"], &["SPAM"])
                    .await
                    .map_err(ProviderError::uncertain)
            }
            "SPAM" => self.labels(token, id, &["SPAM"], &["INBOX"]).await,
            value if value.starts_with("Label_") => self.labels(token, id, &[value], &[]).await,
            _ => Err(ProviderError::new("mail_capability_unavailable")),
        }
    }

    pub(crate) async fn trash(&self, token: &str, id: &str) -> Result<()> {
        self.json(
            Method::POST,
            self.url(&["messages", id, "trash"])?,
            token,
            None,
            MAX_JSON_BYTES,
        )
        .await?;
        Ok(())
    }
}
