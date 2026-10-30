//! Owner-controlled configuration. No credential values enter MCP or diagnostics.
use serde::Deserialize;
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
    pub credential_file: PathBuf,
    pub state_dir: PathBuf,
    #[serde(default)]
    pub allow_writes: bool,
    #[serde(default = "timeout")]
    pub timeout_seconds: u64,
}
fn timeout() -> u64 {
    15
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
    let metadata = file.metadata().map_err(|_| "private_file_unavailable")?;
    if !metadata.is_file()
        || metadata.mode() & 0o077 != 0
        || metadata.nlink() != 1
        || metadata.uid() != rustix::process::geteuid().as_raw()
        || metadata.len() > max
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
        let config: Self = serde_json::from_slice(&private_file(path, 16_384)?)
            .map_err(|_| "invalid_mcp_configuration")?;
        let url = reqwest::Url::parse(&config.service_url).map_err(|_| "invalid_service_url")?;
        let host = url
            .host_str()
            .and_then(|s| s.trim_matches(['[', ']']).parse::<std::net::IpAddr>().ok());
        if url.scheme() != "http"
            || !host.is_some_and(|ip| ip.is_loopback())
            || !url.username().is_empty()
            || url.password().is_some()
            || url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
            || url.port().is_none()
            || !config.state_dir.is_absolute()
            || !config.credential_file.is_absolute()
            || !(1..=120).contains(&config.timeout_seconds)
        {
            return Err("explicit_loopback_configuration_required".into());
        }
        Ok(config)
    }

    pub fn client(&self) -> Result<(reqwest::Client, String), String> {
        let bytes = private_file(&self.credential_file, 4096)?;
        let header = std::str::from_utf8(&bytes)
            .map_err(|_| "invalid_credential_file")?
            .trim();
        let token = header
            .strip_prefix("Authorization: Bearer ")
            .ok_or("invalid_credential_file")?;
        if token.is_empty()
            || !token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
        {
            return Err("invalid_credential_file".into());
        }
        let mut authorization = reqwest::header::HeaderValue::from_str(&format!("Bearer {token}"))
            .map_err(|_| "invalid_credential_file")?;
        authorization.set_sensitive(true);
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(reqwest::header::AUTHORIZATION, authorization);
        let client = reqwest::Client::builder()
            .default_headers(headers)
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(self.timeout_seconds))
            .build()
            .map_err(|_| "http_client_unavailable")?;
        let binding = Sha256::digest(format!("{}\0{header}", self.service_url).as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        Ok((client, binding))
    }
}
