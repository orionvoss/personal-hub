//! Real remote adapters; credentials and raw remote errors never implement Debug.
pub(crate) mod cloud;
pub(crate) mod gmail;
pub(crate) mod graph;
pub(crate) mod hosted;
mod hosted_imap;
pub(crate) mod mime;

use reqwest::{
    Client, Method, Url,
    header::{AUTHORIZATION, HeaderValue},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub(crate) const MAX_BODY_BYTES: usize = 64 * 1024;
pub(crate) const MAX_UPLOAD_BYTES: usize = 2 * 1024 * 1024;
pub(crate) const MAX_ATTACHMENTS: usize = 10;
pub(crate) const MAX_JSON_BYTES: usize = 8 * 1024 * 1024;
// Ten supported 2 MiB attachments expand to about 27.4 MiB in MIME. Keep the
// received/sent-copy ceiling consistent with our 32 MiB immutable BLOB limit.
pub(crate) const MAX_MIME_BYTES: usize = 32 * 1024 * 1024;
pub(crate) const MAX_ATTACHMENT_BYTES: usize = 10 * 1024 * 1024;
pub(crate) const MAX_MESSAGE_BYTES: usize = 50 * 1024 * 1024;
pub(crate) const MAX_BATCH_BYTES: usize = 128 * 1024 * 1024;
pub(crate) const MAX_MESSAGES: usize = 2000;
pub(crate) const MAX_PAGES: usize = 200;
pub(crate) const MAX_FOLDERS: usize = 200;
pub(crate) const MAX_REMOTE_ATTACHMENTS: usize = 100;

#[derive(Clone, Copy, Debug)]
pub(crate) struct ProviderError {
    pub(crate) code: &'static str,
    pub(crate) uncertain: bool,
}

impl ProviderError {
    pub(crate) fn new(code: &'static str) -> Self {
        Self {
            code,
            uncertain: false,
        }
    }

    pub(crate) fn uncertain(mut self) -> Self {
        self.uncertain = true;
        self
    }
}

impl std::fmt::Display for ProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code)
    }
}

impl std::error::Error for ProviderError {}

pub(crate) type Result<T> = std::result::Result<T, ProviderError>;

pub(super) fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or("").to_owned()
}

pub(super) fn remote_id(value: &Value, key: &str) -> Result<String> {
    let id = value[key]
        .as_str()
        .ok_or_else(|| ProviderError::new("mail_invalid_remote_response"))?;
    if id.is_empty() || id.len() > 2048 || id.chars().any(char::is_control) {
        return Err(ProviderError::new("mail_invalid_remote_response"));
    }
    Ok(id.to_owned())
}

// Shared provider request and response data; these are not synchronized mailbox objects.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Address {
    pub(crate) name: String,
    pub(crate) address: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Upload {
    pub(crate) name: String,
    pub(crate) content_type: String,
    pub(crate) bytes: Vec<u8>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Draft {
    pub(crate) subject: String,
    pub(crate) body_text: String,
    pub(crate) body_html: String,
    pub(crate) to: Vec<Address>,
    pub(crate) cc: Vec<Address>,
    pub(crate) bcc: Vec<Address>,
    pub(crate) attachments: Vec<Upload>,
}

impl Draft {
    pub(crate) fn validate(&self) -> Result<()> {
        if self.subject.len() > 1024
            || self
                .subject
                .chars()
                .any(|c| matches!(c, '\r' | '\n' | '\0'))
            || self.body_text.len().saturating_add(self.body_html.len()) > MAX_BODY_BYTES
            || self.to.len() + self.cc.len() + self.bcc.len() > 100
            || self.attachments.len() > MAX_ATTACHMENTS
            || self.to.iter().chain(&self.cc).chain(&self.bcc).any(|a| {
                a.address.is_empty()
                    || a.address.len() > 320
                    || !a.address.contains('@')
                    || a.address.chars().any(char::is_control)
                    || a.name.len() > 512
                    || a.name.chars().any(char::is_control)
            })
            || self.attachments.iter().any(|a| {
                a.bytes.len() > MAX_UPLOAD_BYTES
                    || a.name.is_empty()
                    || a.name.len() > 255
                    || a.name.chars().any(char::is_control)
                    || a.content_type.len() > 255
                    || a.content_type.chars().any(char::is_control)
            })
        {
            return Err(ProviderError::new("mail_invalid_draft"));
        }
        Ok(())
    }
}

pub(crate) enum DraftMode<'a> {
    New,
    Reply(&'a str),
    ReplyAll(&'a str),
    Forward(&'a str),
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Tokens {
    pub(crate) access_token: String,
    pub(crate) refresh_token: String,
    pub(crate) expires_at: i64,
}

#[derive(Clone)]
pub(crate) struct RemoteAccount {
    pub(crate) id: String,
    pub(crate) address: String,
    pub(crate) name: String,
}

#[derive(Clone)]
pub(crate) struct RemoteFolder {
    pub(crate) id: String,
    pub(crate) parent_id: Option<String>,
    pub(crate) name: String,
}

#[derive(Clone)]
pub(crate) struct RemoteAttachment {
    pub(crate) remote_id: String,
    pub(crate) name: String,
    pub(crate) content_type: String,
    pub(crate) byte_length: u64,
    pub(crate) bytes: Option<Vec<u8>>,
    pub(crate) complete: bool,
    pub(crate) reference_url: Option<String>,
    pub(crate) raw: Value,
}

#[derive(Clone)]
pub(crate) struct RemoteMessage {
    pub(crate) id: String,
    pub(crate) folder_id: String,
    pub(crate) folder_ids: Vec<String>,
    pub(crate) thread_id: Option<String>,
    pub(crate) subject: String,
    pub(crate) from: Option<Address>,
    pub(crate) to: Vec<Address>,
    pub(crate) cc: Vec<Address>,
    pub(crate) reply_to: Vec<Address>,
    pub(crate) bcc: Vec<Address>,
    pub(crate) received_at: Option<String>,
    pub(crate) sent_at: Option<String>,
    pub(crate) is_read: bool,
    pub(crate) is_draft: bool,
    pub(crate) remote_revision: Option<String>,
    pub(crate) body_text: String,
    pub(crate) body_html: String,
    pub(crate) raw: Value,
    pub(crate) mime: Option<Vec<u8>>,
    pub(crate) attachments: Vec<RemoteAttachment>,
}

impl RemoteMessage {
    pub(crate) fn byte_length(&self) -> usize {
        self.raw.to_string().len()
            + self.mime.as_ref().map_or(0, Vec::len)
            + self
                .attachments
                .iter()
                .map(|a| a.bytes.as_ref().map_or(0, Vec::len))
                .sum::<usize>()
    }
}

pub(crate) struct Delta {
    pub(crate) messages: Vec<RemoteMessage>,
    pub(crate) removed: Vec<String>,
    pub(crate) cursor: String,
}

pub(crate) struct MailboxSnapshot {
    pub(crate) folders: Vec<RemoteFolder>,
    pub(crate) messages: Vec<RemoteMessage>,
}

pub(crate) struct SendAccepted {
    pub(crate) remote_ids: Vec<String>,
}

pub(super) fn endpoint(base: &Url, segments: &[&str]) -> Result<Url> {
    let mut url = base.clone();
    url.set_query(None);
    let mut path = url
        .path_segments_mut()
        .map_err(|_| ProviderError::new("mail_invalid_configuration"))?;
    path.pop_if_empty();
    for segment in segments {
        if segment.is_empty()
            || segment.len() > 2048
            || matches!(*segment, "." | "..")
            || segment.chars().any(char::is_control)
        {
            return Err(ProviderError::new("mail_invalid_remote_id"));
        }
        path.push(segment);
    }
    drop(path);
    Ok(url)
}

fn decode_path(value: &str) -> Result<String> {
    let raw = value.as_bytes();
    let mut bytes = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%' {
            if i + 2 >= raw.len() {
                return Err(ProviderError::new("mail_unsafe_remote_link"));
            }
            let hex = |b: u8| char::from(b).to_digit(16).map(|n| n as u8);
            bytes.push(
                hex(raw[i + 1])
                    .and_then(|a| hex(raw[i + 2]).map(|b| a * 16 + b))
                    .ok_or_else(|| ProviderError::new("mail_unsafe_remote_link"))?,
            );
            i += 3;
        } else {
            bytes.push(raw[i]);
            i += 1;
        }
    }
    String::from_utf8(bytes).map_err(|_| ProviderError::new("mail_unsafe_remote_link"))
}

fn normalized_path(url: &Url) -> Result<Vec<String>> {
    let mut output = Vec::new();
    for part in url
        .path_segments()
        .ok_or_else(|| ProviderError::new("mail_unsafe_remote_link"))?
    {
        let part = decode_path(part)?;
        let lower = part.to_ascii_lowercase();
        if lower.starts_with("mailfolders('") && part.ends_with("')") {
            output.push("mailfolders".into());
            output.push(part[13..part.len() - 2].to_owned());
        } else if matches!(
            (output.len(), lower.as_str()),
            (0, "v1.0")
                | (1, "me")
                | (2, "mailfolders" | "messages")
                | (4, "childfolders" | "messages" | "attachments")
                | (5, "delta")
        ) {
            output.push(lower);
        } else {
            output.push(part);
        }
    }
    Ok(output)
}

pub(super) fn next_url(base: &Url, raw: &str, expected: &Url) -> Result<Url> {
    let url = Url::parse(raw).map_err(|_| ProviderError::new("mail_unsafe_remote_link"))?;
    if raw.len() > 16384
        || url.origin() != base.origin()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || normalized_path(&url)? != normalized_path(expected)?
    {
        return Err(ProviderError::new("mail_unsafe_remote_link"));
    }
    Ok(url)
}

pub(super) fn http_auth(token: &str, bearer: bool) -> Result<HeaderValue> {
    if token.is_empty() || token.len() > 32768 {
        return Err(ProviderError::new("mail_invalid_credentials"));
    }
    let raw = if bearer {
        format!("Bearer {token}")
    } else {
        token.to_owned()
    };
    let mut value =
        HeaderValue::from_str(&raw).map_err(|_| ProviderError::new("mail_invalid_credentials"))?;
    value.set_sensitive(true);
    Ok(value)
}

pub(super) struct HttpResponse {
    pub(super) status: u16,
    pub(super) bytes: Vec<u8>,
}

impl HttpResponse {
    pub(super) fn json(self, write: bool) -> Result<Value> {
        serde_json::from_slice(&self.bytes).map_err(|_| {
            let e = ProviderError::new("mail_invalid_remote_response");
            if write { e.uncertain() } else { e }
        })
    }
}

pub(super) async fn http_send(
    client: &Client,
    method: Method,
    url: Url,
    token: Option<(&str, bool)>,
    body: Option<&Value>,
    limit: usize,
    graph: bool,
) -> Result<HttpResponse> {
    let write = method != Method::GET;
    let mut request = client.request(method, url);
    if let Some((token, bearer)) = token {
        request = request.header(AUTHORIZATION, http_auth(token, bearer)?);
    }
    if graph {
        request = request.header("Prefer", "IdType=\"ImmutableId\", odata.maxpagesize=50");
    }
    if let Some(body) = body {
        request = request.json(body);
    }
    http_receive(request, limit, write).await
}

pub(super) async fn http_receive(
    request: reqwest::RequestBuilder,
    limit: usize,
    write: bool,
) -> Result<HttpResponse> {
    let mut response = request.send().await.map_err(|_| ProviderError {
        code: "mail_remote_unavailable",
        uncertain: write,
    })?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        let code = match status {
            401 => "mail_authorization_required",
            403 => "mail_remote_forbidden",
            404 => "mail_remote_not_found",
            410 => "mail_delta_expired",
            429 => "mail_remote_rate_limited",
            300..=399 => "mail_remote_redirect_rejected",
            500..=599 => "mail_remote_failure",
            _ => "mail_remote_rejected",
        };
        return Err(ProviderError {
            code,
            uncertain: write && status >= 500,
        });
    }
    if response
        .content_length()
        .is_some_and(|size| size > limit as u64)
    {
        return Err(ProviderError {
            code: "mail_remote_content_too_large",
            uncertain: write,
        });
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| ProviderError {
        code: "mail_remote_response_lost",
        uncertain: write,
    })? {
        if bytes.len().saturating_add(chunk.len()) > limit {
            return Err(ProviderError {
                code: "mail_remote_content_too_large",
                uncertain: write,
            });
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(HttpResponse { status, bytes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graph_links_preserve_identity_and_reject_cross_origin_or_collection() {
        let base = Url::parse("https://graph.microsoft.com/v1.0").unwrap();
        let original = endpoint(
            &base,
            &["me", "mailFolders", "AQMkABC=", "messages", "delta"],
        )
        .unwrap();
        assert!(
            next_url(
                &base,
                "https://graph.microsoft.com/v1.0/me/mailfolders('AQMkABC=')/messages/delta?$skiptoken=opaque",
                &original
            )
            .is_ok()
        );
        for bad in [
            "https://evil.invalid/v1.0/me/mailFolders/AQMkABC=/messages/delta",
            "https://graph.microsoft.com/v1.0/me/messages",
            "https://graph.microsoft.com/v1.0/me/mailfolders('AQMkabc=')/messages/delta",
        ] {
            assert!(next_url(&base, bad, &original).is_err());
        }
    }
}
