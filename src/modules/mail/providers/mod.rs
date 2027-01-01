//! Real remote adapters; credentials and raw remote errors never implement Debug.
pub(crate) mod gmail;
pub(crate) mod graph;
pub(crate) mod mime;

use reqwest::{
    Client, Method, Url,
    header::{AUTHORIZATION, HeaderValue},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub(crate) const MAX_JSON_BYTES: usize = 8 * 1024 * 1024;
// Match the immutable BLOB ceiling for received MIME.
pub(crate) const MAX_MIME_BYTES: usize = 32 * 1024 * 1024;
pub(crate) const MAX_ATTACHMENT_BYTES: usize = 10 * 1024 * 1024;
pub(crate) const MAX_MESSAGE_BYTES: usize = 50 * 1024 * 1024;
pub(crate) const MAX_BATCH_BYTES: usize = 128 * 1024 * 1024;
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
pub(crate) struct Tokens {
    pub(crate) access_token: String,
    pub(crate) refresh_token: String,
    pub(crate) expires_at: i64,
}

#[derive(Clone)]
pub(crate) struct RemoteAccount {
    pub(crate) id: String,
    pub(crate) address: String,
}

#[derive(Clone)]
pub(crate) struct RemoteFolder {
    pub(crate) id: String,
    pub(crate) parent_id: Option<String>,
    pub(crate) well_known_name: Option<String>,
    pub(crate) name: String,
}

#[derive(Clone)]
pub(crate) struct RemoteAttachment {
    pub(crate) mime_index: Option<usize>,
    pub(crate) remote_id: String,
    pub(crate) name: String,
    pub(crate) content_type: String,
    pub(crate) byte_length: u64,
    pub(crate) bytes: Option<Vec<u8>>,
    pub(crate) availability: super::AttachmentAvailability,
    pub(crate) reference_url: Option<String>,
    pub(crate) raw: Value,
}

#[derive(Clone, Default)]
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
    pub(crate) content_error: Option<&'static str>,
}

impl RemoteMessage {
    pub(crate) fn clean_headers(&mut self) {
        fn clean(s: &mut String, max: usize) {
            s.retain(|c| !c.is_control());
            s.truncate(s.floor_char_boundary(max));
        }
        fn valid(a: &mut Address) -> bool {
            clean(&mut a.name, 512);
            a.address.len() <= 320
                && !a
                    .address
                    .chars()
                    .any(|c| c.is_control() || c.is_whitespace())
                && a.address
                    .split_once('@')
                    .is_some_and(|(l, r)| !l.is_empty() && !r.is_empty() && !r.contains('@'))
        }
        clean(&mut self.subject, 4096);
        if self
            .thread_id
            .as_ref()
            .is_some_and(|s| s.is_empty() || s.len() > 4096 || s.chars().any(char::is_control))
        {
            self.thread_id = None;
        }
        if self.from.as_mut().is_some_and(|a| !valid(a)) {
            self.from = None;
        }
        for list in [
            &mut self.to,
            &mut self.cc,
            &mut self.bcc,
            &mut self.reply_to,
        ] {
            list.retain_mut(valid);
            list.truncate(100);
        }
        for a in &mut self.attachments {
            clean(&mut a.name, 1024);
            clean(&mut a.content_type, 255);
        }
        for date in [&mut self.sent_at, &mut self.received_at] {
            if date
                .as_ref()
                .is_some_and(|d| chrono::DateTime::parse_from_rfc3339(d).is_err())
            {
                *date = None;
            }
        }
        if let Some(rev) = &mut self.remote_revision {
            clean(rev, 4096);
        }
        self.folder_ids.truncate(200);
    }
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
        if part.is_empty() {
            continue;
        }
        if output.len() == 1 && lower == "users" {
            output.push("users".to_owned());
            continue;
        }
        if output.len() == 2 && output[1] == "users" {
            output[1] = "me".into();
            continue;
        }
        if output.len() == 1 && lower.starts_with("users('") && lower.ends_with("')") {
            output.push("me".into());
            continue;
        }
        if let Some((name, key)) = part.split_once("('")
            && matches!(
                name.to_ascii_lowercase().as_str(),
                "mailfolders" | "messages"
            )
            && let Some(key) = key.strip_suffix("')")
        {
            output.push(name.to_ascii_lowercase());
            output.push(key.replace("''", "'"));
        } else if matches!(
            lower.as_str(),
            "microsoft.graph.delta" | "microsoft.graph.delta()" | "delta()"
        ) && output.len() == 5
        {
            output.push("delta".into());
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
    let url = expected
        .join(raw)
        .map_err(|_| ProviderError::new("mail_unsafe_remote_link"))?;
    if raw.len() > 16384
        || url.origin() != base.origin()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || normalized_path(&url)? != normalized_path(expected)?
    {
        return Err(ProviderError::new("mail_unsafe_remote_link"));
    }
    // Exchange may expand /me to /users(...). Always send credentials to the original
    // delegated collection, preserving the opaque continuation query verbatim.
    let mut bound = expected.clone();
    bound.set_query(url.query());
    Ok(bound)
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
    receive(request, limit, write, false).await
}
async fn token_response(request: reqwest::RequestBuilder) -> Result<Value> {
    receive(request, 128 * 1024, false, true).await?.json(false)
}
async fn receive(
    request: reqwest::RequestBuilder,
    limit: usize,
    write: bool,
    oauth: bool,
) -> Result<HttpResponse> {
    let mut response = request.send().await.map_err(|_| ProviderError {
        code: "mail_remote_unavailable",
        uncertain: write,
    })?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) && !(oauth && matches!(status, 400 | 401 | 403)) {
        let code = match status {
            401 => "mail_authorization_required",
            403 => "mail_remote_forbidden",
            404 => "mail_remote_not_found",
            413 => "mail_remote_content_too_large",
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
    if oauth && status >= 400 {
        let invalid =
            serde_json::from_slice::<Value>(&bytes).is_ok_and(|v| v["error"] == "invalid_grant");
        return Err(ProviderError::new(if invalid {
            "mail_authorization_required"
        } else {
            "mail_remote_rejected"
        }));
    }
    Ok(HttpResponse { bytes })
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
        for good in [
            "/v1.0/users('mailbox')/mailFolders('AQMkABC=')/messages/delta",
            "/v1.0/users/mailbox/mailfolders/AQMkABC=/messages/delta()",
            "?token=x",
            "/v1.0/me/mailFolders(%27AQMkABC%3D%27)/messages/microsoft.graph.delta/",
            "/v1.0/Me/MailFolders/AQMkABC%3D/Messages/Delta",
        ] {
            assert!(next_url(&base, good, &original).is_ok());
        }
        let attachments = endpoint(&base, &["me", "messages", "A", "attachments"]).unwrap();
        assert!(next_url(&base, "/v1.0/me/messages('A')/attachments", &attachments).is_ok());
        for bad in [
            "https://evil.invalid/v1.0/me/mailFolders/AQMkABC=/messages/delta",
            "https://graph.microsoft.com/v1.0/me/messages",
            "https://graph.microsoft.com/v1.0/me/mailfolders('AQMkabc=')/messages/delta",
        ] {
            assert!(next_url(&base, bad, &original).is_err());
        }
    }
}
