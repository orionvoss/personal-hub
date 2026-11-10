use super::{ProviderError, Result};
use reqwest::{
    Client, Method, Url,
    header::{AUTHORIZATION, HeaderValue},
};
use serde_json::Value;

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
pub(super) fn auth(token: &str, bearer: bool) -> Result<HeaderValue> {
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
pub(super) struct Response {
    pub(super) status: u16,
    pub(super) bytes: Vec<u8>,
}
impl Response {
    pub(super) fn json(self, write: bool) -> Result<Value> {
        serde_json::from_slice(&self.bytes).map_err(|_| {
            let e = ProviderError::new("mail_invalid_remote_response");
            if write { e.uncertain() } else { e }
        })
    }
}
pub(super) async fn send(
    client: &Client,
    method: Method,
    url: Url,
    token: Option<(&str, bool)>,
    body: Option<&Value>,
    limit: usize,
    graph: bool,
) -> Result<Response> {
    let write = method != Method::GET;
    let mut request = client.request(method, url);
    if let Some((token, bearer)) = token {
        request = request.header(AUTHORIZATION, auth(token, bearer)?);
    }
    if graph {
        request = request.header("Prefer", "IdType=\"ImmutableId\", odata.maxpagesize=50");
    }
    if let Some(body) = body {
        request = request.json(body);
    }
    receive(request, limit, write).await
}
pub(super) async fn receive(
    request: reqwest::RequestBuilder,
    limit: usize,
    write: bool,
) -> Result<Response> {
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
    Ok(Response { status, bytes })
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
        assert!(next_url(&base,"https://graph.microsoft.com/v1.0/me/mailfolders('AQMkABC=')/messages/delta?$skiptoken=opaque",&original).is_ok());
        for bad in [
            "https://evil.invalid/v1.0/me/mailFolders/AQMkABC=/messages/delta",
            "https://graph.microsoft.com/v1.0/me/messages",
            "https://graph.microsoft.com/v1.0/me/mailfolders('AQMkabc=')/messages/delta",
        ] {
            assert!(next_url(&base, bad, &original).is_err());
        }
    }
}
