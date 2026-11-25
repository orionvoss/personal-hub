//! cloud-mail transport with separate account authorization, mailbox reads and writes.
use super::*;
use crate::modules::mail::config::{Config, checked_url};
use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::{Client, Method, Url};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;

pub(crate) struct Cloud {
    client: Client,
    origin: Url,
    attachment_origins: Vec<Url>,
    attachment_base: Option<Url>,
}

impl Cloud {
    pub(crate) fn new(config: &Config, origin: &str) -> Result<Self> {
        let origin = checked_url(origin, config.allow_loopback_http, true)?;
        if !config.cloud_origins.contains(&origin) {
            return Err(ProviderError::new("mail_cloud_origin_not_allowed"));
        }
        Ok(Self {
            client: config.client()?,
            origin,
            attachment_origins: config.attachment_origins.clone(),
            attachment_base: config.attachment_base.clone(),
        })
    }

    fn url(&self, path: &[&str]) -> Result<Url> {
        let mut parts = vec!["api"];
        parts.extend_from_slice(path);
        endpoint(&self.origin, &parts)
    }

    async fn api(
        &self,
        method: Method,
        url: Url,
        token: Option<&str>,
        body: Option<&Value>,
    ) -> Result<Value> {
        let write = method != Method::GET;
        let raw = http_send(
            &self.client,
            method,
            url,
            token.map(|t| (t, false)),
            body,
            MAX_JSON_BYTES,
            false,
        )
        .await?
        .json(write)?;
        match raw["code"].as_i64() {
            Some(200) => Ok(raw.get("data").cloned().unwrap_or(Value::Null)),
            Some(401) => Err(ProviderError::new("mail_authorization_required")),
            Some(403) => Err(ProviderError::new("mail_remote_forbidden")),
            Some(429) => Err(ProviderError {
                code: "mail_remote_rate_limited",
                uncertain: write,
            }),
            Some(_) => Err(ProviderError {
                code: "mail_remote_rejected",
                uncertain: write,
            }),
            None => Err(ProviderError {
                code: "mail_invalid_remote_response",
                uncertain: write,
            }),
        }
    }

    pub(crate) async fn login(&self, email: &str, password: &str) -> Result<String> {
        if email.is_empty() || email.len() > 320 || password.is_empty() || password.len() > 16384 {
            return Err(ProviderError::new("mail_invalid_credentials"));
        }
        let data = self
            .api(
                Method::POST,
                self.url(&["login"])?,
                None,
                Some(&json!({"email":email,"password":password})),
            )
            .await?;
        let token = data["token"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 32768 && !s.chars().any(char::is_control))
            .ok_or_else(|| ProviderError::new("mail_invalid_token_response"))?;
        Ok(token.to_owned())
    }

    pub(crate) async fn accounts(&self, token: &str) -> Result<Vec<RemoteAccount>> {
        let mut output = Vec::new();
        let mut previous: Option<(i64, i64)> = None;
        let mut seen = HashSet::new();
        for _ in 0..MAX_PAGES {
            let mut url = self.url(&["account", "list"])?;
            url.query_pairs_mut().append_pair("size", "30");
            if let Some((sort, id)) = previous {
                url.query_pairs_mut()
                    .append_pair("lastSort", &sort.to_string())
                    .append_pair("accountId", &id.to_string());
            }
            let raw = self.api(Method::GET, url, Some(token), None).await?;
            let list = raw
                .as_array()
                .filter(|v| v.len() <= 30)
                .ok_or_else(|| ProviderError::new("mail_invalid_remote_response"))?;
            for value in list {
                let id = number(value, "accountId")?;
                let sort = value["sort"]
                    .as_i64()
                    .ok_or_else(|| ProviderError::new("mail_invalid_remote_response"))?;
                if previous.is_some_and(|(s, i)| sort > s || (sort == s && id <= i))
                    || !seen.insert(id)
                {
                    return Err(ProviderError::new("mail_remote_pagination_stalled"));
                }
                let address = value["email"]
                    .as_str()
                    .filter(|s| s.contains('@'))
                    .ok_or_else(|| ProviderError::new("mail_invalid_remote_identity"))?
                    .to_owned();
                output.push(RemoteAccount {
                    id: id.to_string(),
                    address,
                    name: text(value, "name"),
                });
                previous = Some((sort, id));
                if output.len() > MAX_MESSAGES {
                    return Err(ProviderError::new("mail_remote_account_limit"));
                }
            }
            if list.len() < 30 {
                return Ok(output);
            }
        }
        Err(ProviderError::new("mail_remote_page_limit"))
    }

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
            let bytes = http_send(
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
            Some(origin) => endpoint(origin, &segments),
            None => {
                let mut path = vec!["api", "oss"];
                path.extend(segments);
                endpoint(&self.origin, &path)
            }
        }
    }

    pub(crate) async fn send(
        &self,
        token: &str,
        account_id: &str,
        name: &str,
        mode: DraftMode<'_>,
        draft: &Draft,
    ) -> Result<SendAccepted> {
        draft.validate()?;
        if !draft.cc.is_empty() || !draft.bcc.is_empty() {
            return Err(ProviderError::new("mail_cloud_cc_bcc_unsupported"));
        }
        if draft.to.is_empty() || name.len() > 512 || name.chars().any(char::is_control) {
            return Err(ProviderError::new("mail_invalid_draft"));
        }
        let account_id = id_number(account_id)?;
        let (send_type, email_id) = match mode {
            DraftMode::New => ("send", None),
            DraftMode::Reply(id) | DraftMode::ReplyAll(id) => ("reply", Some(id_number(id)?)),
            DraftMode::Forward(_) => ("forward", None),
        };
        let body = send_body(account_id, name, send_type, email_id, draft);
        // This API may return failure after delivery when storing sent copies/attachments; all send errors require reconciliation.
        let raw = self
            .api(
                Method::POST,
                self.url(&["email", "send"])?,
                Some(token),
                Some(&body),
            )
            .await
            .map_err(ProviderError::uncertain)?;
        let list = raw
            .as_array()
            .filter(|v| !v.is_empty())
            .ok_or_else(|| ProviderError::new("mail_send_response_uncertain").uncertain())?;
        let mut remote_ids = Vec::new();
        for message in list {
            let id = number(message, "emailId").map_err(ProviderError::uncertain)?;
            if number(message, "accountId").map_err(ProviderError::uncertain)? != account_id {
                return Err(ProviderError::new("mail_remote_identity_mismatch").uncertain());
            }
            remote_ids.push(id.to_string());
        }
        Ok(SendAccepted { remote_ids })
    }

    pub(crate) async fn set_read(&self, token: &str, id: &str, is_read: bool) -> Result<()> {
        if !is_read {
            return Err(ProviderError::new("mail_cloud_unread_unsupported"));
        }
        self.api(
            Method::PUT,
            self.url(&["email", "read"])?,
            Some(token),
            Some(&json!({"emailIds":[id_number(id)?]})),
        )
        .await?;
        Ok(())
    }

    pub(crate) async fn delete(&self, token: &str, id: &str) -> Result<()> {
        let mut url = self.url(&["email", "delete"])?;
        url.query_pairs_mut()
            .append_pair("emailIds", &id_number(id)?.to_string());
        self.api(Method::DELETE, url, Some(token), None).await?;
        Ok(())
    }
}

fn number(value: &Value, key: &str) -> Result<i64> {
    value[key]
        .as_i64()
        .filter(|v| *v > 0 && *v <= 9_007_199_254_740_991)
        .ok_or_else(|| ProviderError::new("mail_invalid_remote_response"))
}

fn id_number(id: &str) -> Result<i64> {
    let value = id
        .parse::<i64>()
        .ok()
        .filter(|v| *v > 0 && *v <= 9_007_199_254_740_991 && v.to_string() == id)
        .ok_or_else(|| ProviderError::new("mail_invalid_remote_id"))?;
    Ok(value)
}

fn addresses(value: &Value) -> Vec<Address> {
    let decoded = if let Some(s) = value.as_str() {
        serde_json::from_str(s).ok()
    } else {
        Some(value.clone())
    };
    decoded
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|v| {
            let address = v.as_str().or_else(|| v["address"].as_str())?;
            Some(Address {
                name: text(v, "name"),
                address: address.to_owned(),
            })
        })
        .collect()
}

fn parse_message(raw: Value) -> Result<RemoteMessage> {
    let id = number(&raw, "emailId")?.to_string();
    let kind = raw["type"]
        .as_i64()
        .filter(|v| matches!(v, 0 | 1))
        .ok_or_else(|| ProviderError::new("mail_invalid_remote_response"))?;
    let mut to = addresses(&raw["recipient"]);
    if to.is_empty() && !text(&raw, "toEmail").is_empty() {
        to.push(Address {
            name: text(&raw, "toName"),
            address: text(&raw, "toEmail"),
        });
    }
    let from = raw["sendEmail"].as_str().map(|s| Address {
        name: text(&raw, "name"),
        address: s.to_owned(),
    });
    // The pinned source persists SQLite CURRENT_TIMESTAMP (UTC, no offset).
    // Normalize the public timestamp while retaining the exact source in raw.
    let time = raw["createTime"]
        .as_str()
        .map(|value| {
            if let Ok(time) = chrono::DateTime::parse_from_rfc3339(value) {
                return Ok(time.to_rfc3339());
            }
            chrono::NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S")
                .map(|time| time.and_utc().to_rfc3339())
                .map_err(|_| ProviderError::new("mail_invalid_remote_timestamp"))
        })
        .transpose()?;
    let remote_revision = Some(
        Sha256::digest(raw.to_string().as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
    );
    let attachments = raw["attList"]
        .as_array()
        .map(|v| {
            v.iter()
                .cloned()
                .map(parse_attachment)
                .collect::<Result<Vec<_>>>()
        })
        .transpose()?
        .unwrap_or_default();
    Ok(RemoteMessage {
        id,
        folder_id: if kind == 0 { "inbox" } else { "sent" }.into(),
        folder_ids: vec![],
        thread_id: None,
        subject: text(&raw, "subject"),
        from,
        to,
        cc: addresses(&raw["cc"]),
        bcc: vec![],
        reply_to: Vec::new(),
        received_at: if kind == 0 { time.clone() } else { None },
        sent_at: if kind == 1 { time } else { None },
        is_read: raw["unread"].as_i64() == Some(1),
        is_draft: false,
        remote_revision,
        body_text: text(&raw, "text"),
        body_html: text(&raw, "content"),
        raw,
        mime: None,
        attachments,
    })
}

fn parse_attachment(raw: Value) -> Result<RemoteAttachment> {
    let remote_id = number(&raw, "attId")?.to_string();
    let size = raw["size"]
        .as_u64()
        .filter(|v| *v <= MAX_ATTACHMENT_BYTES as u64)
        .ok_or_else(|| ProviderError::new("mail_remote_attachment_too_large"))?;
    Ok(RemoteAttachment {
        remote_id,
        name: text(&raw, "filename"),
        content_type: text(&raw, "mimeType"),
        byte_length: size,
        bytes: None,
        complete: false,
        reference_url: None,
        raw,
    })
}

fn send_body(
    account_id: i64,
    name: &str,
    send_type: &str,
    email_id: Option<i64>,
    draft: &Draft,
) -> Value {
    let attachments: Vec<_> = draft
        .attachments
        .iter()
        .map(|a| json!({"filename":a.name,"type":a.content_type,"content":STANDARD.encode(&a.bytes)}))
        .collect();
    let mut body = json!({"accountId":account_id,"name":name,"sendType":send_type,"emailId":email_id,"receiveEmail":draft.to.iter().map(|a|&a.address).collect::<Vec<_>>(),"subject":draft.subject,"text":draft.body_text,"content":draft.body_html});
    body["attachments"] = Value::Array(attachments);
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mail_cloud_send_body_preserves_attachment_bytes_and_protocol_fields() {
        let draft = Draft {
            subject: "Source subject".into(),
            body_text: "Text\nbody".into(),
            body_html: "<p>HTML</p>".into(),
            to: vec![Address {
                name: "Receiver".into(),
                address: "recipient@example.test".into(),
            }],
            cc: vec![],
            bcc: vec![],
            attachments: vec![Upload {
                name: "中文.bin".into(),
                content_type: "application/octet-stream".into(),
                bytes: vec![0, 1, 255, 10],
            }],
        };
        let body = send_body(11, "Sender", "reply", Some(7), &draft);
        let expected = json!({"accountId":11,"name":"Sender","sendType":"reply","emailId":7,
            "receiveEmail":["recipient@example.test"],"subject":"Source subject","text":"Text\nbody",
            "content":"<p>HTML</p>","attachments":[{"filename":"中文.bin","type":"application/octet-stream","content":"AAH/Cg=="}]});
        assert_eq!(
            serde_json::to_vec(&body).unwrap(),
            serde_json::to_vec(&expected).unwrap()
        );
        assert_eq!(
            STANDARD
                .decode(body["attachments"][0]["content"].as_str().unwrap())
                .unwrap(),
            draft.attachments[0].bytes
        );
    }
}
