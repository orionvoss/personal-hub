use super::{
    Cloud,
    codec::{id_number, number, parse_attachment, parse_message},
    http,
};
use crate::modules::mail::providers::*;
use reqwest::{Method, Url};
use std::collections::HashSet;

impl Cloud {
    pub(crate) async fn sync(&self, token: &str, account_id: &str) -> Result<MailboxSnapshot> {
        let account_id = id_number(account_id)?;
        let mut messages = Vec::new();
        let mut bytes = 0usize;
        let mut pages = 0usize;
        let mut seen = HashSet::new();
        for kind in [0, 1] {
            let mut previous: Option<i64> = None;
            let mut expected_total = None;
            let mut expected_latest = None;
            let mut count = 0usize;
            loop {
                pages += 1;
                if pages > MAX_PAGES {
                    return Err(ProviderError::new("mail_remote_page_limit"));
                }
                let mut url = self.url(&["email", "list"])?;
                url.query_pairs_mut()
                    .append_pair("accountId", &account_id.to_string())
                    .append_pair("allReceive", "0")
                    .append_pair("type", &kind.to_string())
                    .append_pair("size", "50")
                    .append_pair("timeSort", "0");
                if let Some(id) = previous {
                    url.query_pairs_mut()
                        .append_pair("emailId", &id.to_string());
                }
                let data = self.api(Method::GET, url, Some(token), None).await?;
                bytes = bytes.saturating_add(data.to_string().len());
                if bytes > MAX_BATCH_BYTES {
                    return Err(ProviderError::new("mail_remote_batch_limit"));
                }
                let list = data["list"]
                    .as_array()
                    .filter(|v| v.len() <= 50)
                    .ok_or_else(|| ProviderError::new("mail_invalid_remote_response"))?;
                let total = data["total"]
                    .as_u64()
                    .ok_or_else(|| ProviderError::new("mail_invalid_remote_response"))?;
                let latest = data["latestEmail"]["emailId"]
                    .as_i64()
                    .filter(|id| *id >= 0)
                    .ok_or_else(|| ProviderError::new("mail_invalid_remote_response"))?;
                if total > MAX_MESSAGES as u64 {
                    return Err(ProviderError::new("mail_remote_message_limit"));
                }
                // A changing complete-poll boundary is not evidence that a local message disappeared.
                if expected_total.is_some_and(|n| n != total)
                    || expected_latest.is_some_and(|n| n != latest)
                {
                    return Err(ProviderError {
                        code: "mail_remote_mailbox_changed",
                        uncertain: false,
                    });
                }
                expected_total = Some(total);
                expected_latest = Some(latest);
                for value in list {
                    let id = number(value, "emailId")?;
                    if number(value, "accountId")? != account_id
                        || value["type"].as_i64() != Some(kind)
                    {
                        return Err(ProviderError::new("mail_remote_identity_mismatch"));
                    }
                    if previous.is_some_and(|last| id >= last) || !seen.insert(id) {
                        return Err(ProviderError::new("mail_remote_pagination_stalled"));
                    }
                    previous = Some(id);
                    count += 1;
                    messages.push(parse_message(value.clone())?);
                    if messages.len() > MAX_MESSAGES {
                        return Err(ProviderError::new("mail_remote_message_limit"));
                    }
                }
                if list.len() < 50 {
                    if count as u64 != total {
                        return Err(ProviderError::new("mail_remote_incomplete_snapshot"));
                    }
                    break;
                }
            }
        }
        Ok(MailboxSnapshot {
            folders: vec![
                RemoteFolder {
                    id: "inbox".into(),
                    parent_id: None,
                    name: "收件箱".into(),
                },
                RemoteFolder {
                    id: "sent".into(),
                    parent_id: None,
                    name: "已发".into(),
                },
            ],
            messages,
        })
    }
    pub(crate) async fn hydrate(
        &self,
        token: &str,
        metadata: &RemoteMessage,
    ) -> Result<RemoteMessage> {
        let mut message = metadata.clone();
        message.attachments.clear();
        if message.id != number(&message.raw, "emailId")?.to_string() {
            return Err(ProviderError::new("mail_remote_identity_mismatch"));
        }
        let attachments = match message.raw.get("attList") {
            Some(value) => value.clone(),
            None => {
                let mut url = self.url(&["email", "attList"])?;
                url.query_pairs_mut().append_pair("emailId", &message.id);
                self.api(Method::GET, url, Some(token), None).await?
            }
        };
        let list = attachments
            .as_array()
            .filter(|a| a.len() <= MAX_REMOTE_ATTACHMENTS)
            .ok_or_else(|| ProviderError::new("mail_remote_attachment_limit"))?;
        let mut seen = HashSet::new();
        for raw in list {
            if raw.get("emailId").is_some() && number(raw, "emailId")?.to_string() != message.id {
                return Err(ProviderError::new("mail_remote_identity_mismatch"));
            }
            if raw.get("accountId").is_some() && raw["accountId"] != message.raw["accountId"] {
                return Err(ProviderError::new("mail_remote_identity_mismatch"));
            }
            let mut attachment = parse_attachment(raw.clone())?;
            if !seen.insert(attachment.remote_id.clone()) {
                return Err(ProviderError::new("mail_invalid_remote_response"));
            }
            let url = self.attachment_url(raw)?;
            // Only the same API origin receives its JWT; explicitly allowed object stores never do.
            let auth = (url.origin() == self.origin.origin()
                && url.path().starts_with("/api/oss/"))
            .then_some((token, false));
            let bytes = http::send(
                &self.client,
                Method::GET,
                url,
                auth,
                None,
                MAX_ATTACHMENT_BYTES,
                false,
            )
            .await?
            .bytes;
            if bytes.len() as u64 != attachment.byte_length {
                return Err(ProviderError::new("mail_attachment_size_mismatch"));
            }
            attachment.bytes = Some(bytes);
            attachment.complete = true;
            message.attachments.push(attachment);
            if message.byte_length() > MAX_MESSAGE_BYTES {
                return Err(ProviderError::new("mail_remote_message_too_large"));
            }
        }
        Ok(message)
    }
    fn attachment_url(&self, raw: &Value) -> Result<Url> {
        let key = raw["key"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 2048)
            .ok_or_else(|| ProviderError::new("mail_invalid_attachment"))?;
        if key.contains("://") {
            let url =
                Url::parse(key).map_err(|_| ProviderError::new("mail_unsafe_attachment_link"))?;
            if !url.username().is_empty()
                || url.password().is_some()
                || url.fragment().is_some()
                || url.query().is_some()
                || !self
                    .attachment_origins
                    .iter()
                    .any(|allowed| allowed.origin() == url.origin())
            {
                return Err(ProviderError::new("mail_unsafe_attachment_link"));
            }
            return Ok(url);
        }
        // Source keys are storage keys, never arbitrary paths or URLs. Explicit object origins use that key directly.
        let segments: Vec<_> = key.split('/').collect();
        if segments.iter().any(|s| {
            s.is_empty()
                || matches!(*s, "." | "..")
                || s.contains(['\\', '%', '?', '#'])
                || s.chars().any(char::is_control)
        }) {
            return Err(ProviderError::new("mail_unsafe_attachment_link"));
        }
        match self.attachment_base.as_ref() {
            Some(origin) => http::endpoint(origin, &segments),
            None => {
                let mut path = vec!["api", "oss"];
                path.extend(segments);
                http::endpoint(&self.origin, &path)
            }
        }
    }
}
