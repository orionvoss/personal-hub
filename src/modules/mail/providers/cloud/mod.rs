//! cloud-mail transport with separate account authorization, mailbox reads and writes.
mod auth;
mod codec;
mod read;
mod write;

use super::{MAX_JSON_BYTES, ProviderError, Result, http};
use crate::modules::mail::config::{Config, checked_url};
use reqwest::{Client, Method, Url};
use serde_json::Value;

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
        http::endpoint(&self.origin, &parts)
    }
    async fn api(
        &self,
        method: Method,
        url: Url,
        token: Option<&str>,
        body: Option<&Value>,
    ) -> Result<Value> {
        let write = method != Method::GET;
        let raw = http::send(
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
}
