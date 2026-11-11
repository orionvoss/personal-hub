//! Gmail v1: OAuth, label-aware synchronization and explicit remote writes.
mod auth;
mod read;
mod write;

pub(crate) use read::valid_history_id;

use super::{MAX_JSON_BYTES, ProviderError, Result, http};
use crate::modules::mail::config::{Config, GmailConfig};
use reqwest::{Client, Method, Url};
use serde_json::Value;

pub(crate) const ALL_MAIL: &str = "ALL_MAIL";
pub(crate) struct Gmail {
    client: Client,
    config: GmailConfig,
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
        let base = http::endpoint(&self.config.base, &["users", "me"])?;
        http::endpoint(&base, segments)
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
        http::send(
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
}
