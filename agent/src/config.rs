//! Private agent configuration loading and atomic 0600 saving.

use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentFileConfig {
    pub server_url: String,
    pub server_id: String,
    pub device_token: String,
    #[serde(default)]
    pub spool_path: Option<PathBuf>,
}

impl AgentFileConfig {
    pub fn load(path: &Path) -> Result<Self, String> {
        let meta = fs::symlink_metadata(path)
            .map_err(|e| format!("cannot stat agent config {}: {e}", path.display()))?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err("agent config must be a regular file (not a symlink)".to_owned());
        }
        if meta.mode() & 0o077 != 0 {
            return Err(
                "agent config must not grant group or other permissions (expected 0600)".to_owned(),
            );
        }
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("cannot read agent config {}: {e}", path.display()))?;
        let cfg: Self =
            serde_json::from_str(&raw).map_err(|e| format!("invalid agent config JSON: {e}"))?;
        validate_server_url(&cfg.server_url)?;
        if !probe_core::valid_probe_id(&cfg.server_id) {
            return Err("invalid server_id in agent config".to_owned());
        }
        if !cfg.device_token.starts_with("phubp.") {
            return Err("invalid device_token format in agent config".to_owned());
        }
        Ok(cfg)
    }

    pub fn save_atomic(&self, path: &Path) -> Result<(), String> {
        let parent = path
            .parent()
            .ok_or_else(|| "config path must have a parent directory".to_owned())?;
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create config directory {}: {e}", parent.display()))?;
        }
        let data = serde_json::to_vec_pretty(self)
            .map_err(|e| format!("cannot serialize agent config: {e}"))?;
        let tmp_name = format!(
            ".{}.tmp.{}",
            path.file_name().and_then(|n| n.to_str()).unwrap_or("agent"),
            probe_core::random_hex(6)?
        );
        let tmp_path = parent.join(tmp_name);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
            .open(&tmp_path)
            .map_err(|e| format!("cannot create temp config file: {e}"))?;
        file.write_all(&data)
            .and_then(|()| file.write_all(b"\n"))
            .and_then(|()| file.sync_all())
            .map_err(|e| {
                let _ = fs::remove_file(&tmp_path);
                format!("cannot write temp config file: {e}")
            })?;
        drop(file);
        fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("cannot chmod config: {e}"))?;
        fs::rename(&tmp_path, path).map_err(|e| {
            let _ = fs::remove_file(&tmp_path);
            format!("cannot publish config atomically: {e}")
        })?;
        Ok(())
    }

    pub fn resolved_spool_path(&self, config_path: &Path, override_path: Option<&Path>) -> PathBuf {
        if let Some(p) = override_path {
            return p.to_owned();
        }
        if let Some(p) = &self.spool_path {
            return p.clone();
        }
        let parent = config_path.parent().unwrap_or_else(|| Path::new("."));
        parent.join("spool.json")
    }
}

pub fn allow_insecure_loopback() -> bool {
    std::env::var_os("PERSONAL_HUB_AGENT_ALLOW_INSECURE_LOOPBACK").is_some_and(|v| v == "1")
}

pub fn validate_server_url(raw: &str) -> Result<reqwest::Url, String> {
    let url = reqwest::Url::parse(raw).map_err(|_| "invalid server URL".to_owned())?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("server URL must not contain credentials, query, or fragment".to_owned());
    }
    if url.scheme() == "https" {
        return Ok(url);
    }
    if url.scheme() == "http" && allow_insecure_loopback() {
        let host = url
            .host_str()
            .ok_or_else(|| "server URL missing host".to_owned())?
            .trim_matches(['[', ']']);
        let ip: std::net::IpAddr = host
            .parse()
            .map_err(|_| "insecure HTTP only allowed for literal loopback IP".to_owned())?;
        if ip.is_loopback() {
            return Ok(url);
        }
    }
    Err("server URL must use HTTPS (set PERSONAL_HUB_AGENT_ALLOW_INSECURE_LOOPBACK=1 only for local loopback tests)".to_owned())
}

pub fn read_token_file(path: &Path) -> Result<String, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("cannot stat token file: {e}"))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err("token file must be a regular file".to_owned());
    }
    if meta.len() > 1024 {
        return Err("token file unexpectedly large".to_owned());
    }
    if meta.mode() & 0o077 != 0 {
        return Err("token file must not be group or world readable".to_owned());
    }
    let token = fs::read_to_string(path)
        .map_err(|e| format!("cannot read token file: {e}"))?
        .trim()
        .to_owned();
    if token.is_empty() {
        return Err("token file is empty".to_owned());
    }
    Ok(token)
}
