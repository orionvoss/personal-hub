//! Mox owns SMTP, canonical MIME, mailbox state and its durable queue.
mod control;
mod imap;
mod send;

use super::{ProviderError, Result};
use crate::modules::mail::config::{Config, HostedConfig};
pub(crate) use control::Delivery;
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Credentials {
    pub(crate) address: String,
    pub(crate) password: String,
}
#[derive(Clone)]
pub(crate) struct Hosted {
    config: HostedConfig,
    client: reqwest::Client,
}
impl Hosted {
    pub(crate) fn new(config: &Config) -> Result<Self> {
        let hosted = config
            .hosted
            .clone()
            .ok_or_else(|| ProviderError::new("mail_hosted_not_configured"))?;
        let client = reqwest::Client::builder()
            .tls_backend_native()
            .tls_version_min(reqwest::tls::Version::TLS_1_2)
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .retry(reqwest::retry::never())
            .connect_timeout(std::time::Duration::from_secs(10))
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .map_err(|_| ProviderError::new("mail_http_unavailable"))?;
        Ok(Self {
            config: hosted,
            client,
        })
    }
    pub(crate) fn credentials(token: &str) -> Result<Credentials> {
        let c: Credentials = serde_json::from_str(token)
            .map_err(|_| ProviderError::new("mail_invalid_credentials"))?;
        if c.password.is_empty()
            || c.password.len() > 4096
            || c.password.chars().any(char::is_control)
            || !valid_address(&c.address)
        {
            return Err(ProviderError::new("mail_invalid_credentials"));
        }
        Ok(c)
    }
    pub(crate) fn allowed_address(&self, address: &str) -> bool {
        valid_address(address)
            && address.rsplit_once('@').is_some_and(|(_, domain)| {
                self.config
                    .domains
                    .iter()
                    .any(|v| v.eq_ignore_ascii_case(domain))
            })
    }
}
pub(crate) fn valid_address(address: &str) -> bool {
    address.len() <= 254
        && address.split('@').count() == 2
        && address.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty()
                && local.len() <= 64
                && !domain.is_empty()
                && !local.starts_with('.')
                && !local.ends_with('.')
                && !local.contains("..")
                && local
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
                && domain
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
        })
}
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|_| ProviderError::new("mail_hosted_worker_failed"))?
}
