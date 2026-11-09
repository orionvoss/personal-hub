//! Configuration has no password or manually managed credential-file path.
use super::private_fs;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Config {
    pub service_url: String,
    pub state_dir: PathBuf,
    #[serde(default)]
    pub allow_writes: bool,
    #[serde(default = "timeout")]
    pub timeout_seconds: u64,
}
fn timeout() -> u64 {
    15
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LoginState {
    pub format: u8,
    pub service_url: String,
    pub client_id: String,
    pub client_secret: String,
    pub session_token: String,
}

impl LoginState {
    pub fn validate(&self, service_url: &str) -> Result<(), String> {
        if self.format != 1
            || self.service_url != service_url
            || !crate::core::identity::valid_id(&self.client_id)
            || !crate::core::sync::valid_generation(&self.client_secret)
            || !self
                .session_token
                .strip_prefix(&format!("phub2.{}.", self.client_id))
                .is_some_and(crate::core::sync::valid_generation)
        {
            return Err("invalid_login_state".into());
        }
        Ok(())
    }

    pub fn binding(&self) -> String {
        Sha256::digest(
            format!(
                "client-v1\0{}\0{}\0{}",
                self.service_url, self.client_id, self.client_secret
            )
            .as_bytes(),
        )
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
    }
}

impl Config {
    pub fn load(path: &Path) -> Result<Self, String> {
        let config: Self = serde_json::from_slice(&private_fs::read(path, 16384)?)
            .map_err(|_| "invalid_mcp_configuration")?;
        config.origin()?;
        if !private_fs::absolute_local_path(&config.state_dir)
            || !(1..=120).contains(&config.timeout_seconds)
        {
            return Err("invalid_mcp_configuration".into());
        }
        Ok(config)
    }

    pub fn origin(&self) -> Result<reqwest::Url, String> {
        let url = reqwest::Url::parse(&self.service_url).map_err(|_| "invalid_service_url")?;
        let loopback = url
            .host_str()
            .and_then(|s| s.trim_matches(['[', ']']).parse::<std::net::IpAddr>().ok())
            .is_some_and(|ip| ip.is_loopback());
        let allowed = match url.scheme() {
            "http" => loopback && url.port().is_some(),
            "https" => {
                url.host_str().is_some()
                    && self
                        .service_url
                        .strip_suffix('/')
                        .unwrap_or(&self.service_url)
                        == url.origin().ascii_serialization()
            }
            _ => false,
        };
        if !allowed
            || !url.username().is_empty()
            || url.password().is_some()
            || url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err("https_origin_or_explicit_loopback_required".into());
        }
        Ok(url)
    }

    pub fn http(&self, token: Option<&str>) -> Result<reqwest::Client, String> {
        let mut headers = reqwest::header::HeaderMap::new();
        if let Some(token) = token {
            let mut value = reqwest::header::HeaderValue::from_str(&format!("Bearer {token}"))
                .map_err(|_| "invalid_login_state")?;
            value.set_sensitive(true);
            headers.insert(reqwest::header::AUTHORIZATION, value);
        }
        reqwest::Client::builder()
            .default_headers(headers)
            .tls_backend_native()
            .tls_version_min(reqwest::tls::Version::TLS_1_2)
            .https_only(self.origin()?.scheme() == "https")
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(self.timeout_seconds))
            .build()
            .map_err(|_| "http_client_unavailable".into())
    }
    pub fn login_state(&self) -> Result<LoginState, String> {
        let a: LoginState =
            serde_json::from_slice(&private_fs::read(&self.state_dir.join("login.json"), 8192)?)
                .map_err(|_| "login_required")?;
        a.validate(&self.service_url)?;
        Ok(a)
    }
    pub fn client(&self) -> Result<(reqwest::Client, String), String> {
        let a = self.login_state()?;
        Ok((self.http(Some(&a.session_token))?, a.binding()))
    }
}
