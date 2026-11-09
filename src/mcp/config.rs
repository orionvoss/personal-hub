//! Configuration has no password or manually managed credential-file path.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::MetadataExt,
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

pub(super) fn private_file(path: &Path, max: u64) -> Result<Vec<u8>, String> {
    use std::{io::Read, os::unix::fs::OpenOptionsExt};
    if !path.is_absolute() {
        return Err("absolute_private_path_required".into());
    }
    let mut file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
        .open(path)
        .map_err(|_| "private_file_unavailable")?;
    let m = file.metadata().map_err(|_| "private_file_unavailable")?;
    if !m.is_file()
        || m.mode() & 0o077 != 0
        || m.nlink() != 1
        || m.uid() != rustix::process::geteuid().as_raw()
        || m.len() > max
    {
        return Err("private_file_permissions_required".into());
    }
    let mut bytes = Vec::new();
    file.by_ref()
        .take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "private_file_unavailable")?;
    if bytes.len() as u64 > max {
        return Err("private_file_too_large".into());
    }
    Ok(bytes)
}
impl Config {
    pub fn load(path: &Path) -> Result<Self, String> {
        let config: Self = serde_json::from_slice(&private_file(path, 16384)?)
            .map_err(|_| "invalid_mcp_configuration")?;
        let u = reqwest::Url::parse(&config.service_url).map_err(|_| "invalid_service_url")?;
        let host = u
            .host_str()
            .and_then(|s| s.trim_matches(['[', ']']).parse::<std::net::IpAddr>().ok());
        if u.scheme() != "http"
            || !host.is_some_and(|ip| ip.is_loopback())
            || !u.username().is_empty()
            || u.password().is_some()
            || u.path() != "/"
            || u.query().is_some()
            || u.fragment().is_some()
            || u.port().is_none()
            || !config.state_dir.is_absolute()
            || !(1..=120).contains(&config.timeout_seconds)
        {
            return Err("explicit_loopback_configuration_required".into());
        }
        Ok(config)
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
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(self.timeout_seconds))
            .build()
            .map_err(|_| "http_client_unavailable".into())
    }
    pub fn login_state(&self) -> Result<LoginState, String> {
        let a: LoginState =
            serde_json::from_slice(&private_file(&self.state_dir.join("login.json"), 8192)?)
                .map_err(|_| "login_required")?;
        a.validate(&self.service_url)?;
        Ok(a)
    }
    pub fn client(&self) -> Result<(reqwest::Client, String), String> {
        let a = self.login_state()?;
        Ok((self.http(Some(&a.session_token))?, a.binding()))
    }
}
