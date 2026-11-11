//! Microsoft Graph transport; authorization, reading and writes retain distinct boundaries.
mod auth;
mod codec;
mod read;
mod write;

pub(crate) use auth::pkce;
pub(crate) use read::valid_cursor_shape;

use super::{MAX_JSON_BYTES, ProviderError, Result, http};
use crate::modules::mail::config::{Config, GraphConfig};
use reqwest::{Client, Method, Url};
use serde_json::Value;

pub(crate) struct Graph {
    client: Client,
    config: GraphConfig,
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
        http::endpoint(&self.config.base, segments)
    }
    async fn json(
        &self,
        method: Method,
        url: Url,
        token: &str,
        body: Option<&Value>,
    ) -> Result<Value> {
        let write = method != Method::GET;
        http::send(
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
}
