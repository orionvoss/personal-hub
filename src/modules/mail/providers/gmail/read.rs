use super::{ALL_MAIL, Gmail};
use crate::modules::mail::providers::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::Method;
use std::collections::BTreeSet;

pub(crate) struct Changes {
    pub(crate) ids: BTreeSet<String>,
    pub(crate) cursor: String,
    pub(crate) full: bool,
}
// IDs, never complete MIME messages, are held during a round. Explicit limits fail closed.
const MAX_IDS: usize = 100_000;
const MAX_LIST_PAGES: usize = 2000;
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
        let mime = URL_SAFE_NO_PAD
            .decode(encoded.trim_end_matches('='))
            .map_err(|_| ProviderError::new("mail_invalid_mime_encoding"))?;
        if mime.len() > MAX_MIME_BYTES {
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
        super::super::mime::hydrate(&mime, &mut message)?;
        if message.byte_length() > MAX_MESSAGE_BYTES {
            return Err(ProviderError::new("mail_remote_message_too_large"));
        }
        Ok(message)
    }
}
