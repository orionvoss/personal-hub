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

pub struct StagedConfigFile {
    tmp_path: PathBuf,
    target_path: PathBuf,
    committed: bool,
}

impl StagedConfigFile {
    /// Pre-create and verify write permission for a 0600 temp config file BEFORE
    /// consuming any one-time enrollment token against the server.
    pub fn prepare(path: &Path) -> Result<Self, String> {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or_else(|| "config path must have a parent directory".to_owned())?;
        if path.try_exists().map_err(|e| e.to_string())? || path.is_symlink() {
            return Err("existing agent config, refusing to replace registration".into());
        }
        if !parent.exists() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create config directory {}: {e}", parent.display()))?;
        }
        let parent_meta = fs::metadata(parent)
            .map_err(|e| format!("cannot stat config directory {}: {e}", parent.display()))?;
        if !parent_meta.is_dir() {
            return Err(format!(
                "config parent {} is not a directory",
                parent.display()
            ));
        }
        let tmp_name = format!(
            ".{}.tmp.{}",
            path.file_name().and_then(|n| n.to_str()).unwrap_or("agent"),
            probe_core::random_hex(6)?
        );
        let tmp_path = parent.join(tmp_name);
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
            .open(&tmp_path)
            .map_err(|e| {
                format!(
                    "cannot create temp config file in {}: {e} (check directory ownership and permissions before consuming enrollment token)",
                    parent.display()
                )
            })?;
        drop(file);
        if let Err(e) = fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600)) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("cannot chmod temp config: {e}"));
        }
        Ok(Self {
            tmp_path,
            target_path: path.to_owned(),
            committed: false,
        })
    }

    pub fn commit(mut self, cfg: &AgentFileConfig) -> Result<(), String> {
        let data = serde_json::to_vec_pretty(cfg)
            .map_err(|e| format!("cannot serialize agent config: {e}"))?;
        let mut file = OpenOptions::new()
            .write(true)
            .truncate(true)
            .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
            .open(&self.tmp_path)
            .map_err(|e| format!("cannot reopen temp config file: {e}"))?;
        file.write_all(&data)
            .and_then(|()| file.write_all(b"\n"))
            .and_then(|()| file.sync_all())
            .map_err(|e| format!("cannot write temp config file: {e}"))?;
        drop(file);
        fs::set_permissions(&self.tmp_path, fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("cannot chmod config: {e}"))?;
        fs::hard_link(&self.tmp_path, &self.target_path)
            .map_err(|e| format!("cannot publish config atomically: {e}"))?;
        fs::remove_file(&self.tmp_path).map_err(|e| e.to_string())?;
        self.committed = true;
        Ok(())
    }
}

impl Drop for StagedConfigFile {
    fn drop(&mut self) {
        if !self.committed {
            let _ = fs::remove_file(&self.tmp_path);
        }
    }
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
    if url.scheme() == "https" || probe_core::private_agent_addr(raw).is_some() {
        return Ok(url);
    }
    if url.scheme() == "http" && allow_insecure_loopback() {
        let host = url
            .host_str()
            .ok_or_else(|| "server URL missing host".to_owned())?
            .trim_matches(['[', ']']);
        let ip: std::net::IpAddr = host
            .parse()
            .map_err(|_| "HTTP requires a literal private IPv4 or test loopback IP".to_owned())?;
        if ip.is_loopback() {
            return Ok(url);
        }
    }
    Err("server URL must use HTTPS or HTTP on an RFC1918 IPv4 address (set PERSONAL_HUB_AGENT_ALLOW_INSECURE_LOOPBACK=1 only for local loopback tests)".to_owned())
}

#[test]
fn agent_server_url_allows_https_and_only_literal_private_http_origins() {
    for origin in [
        "https://agent.example.org",
        "http://10.8.0.1:3001",
        "http://172.16.0.1:3001/",
        "http://192.168.1.1",
    ] {
        assert!(validate_server_url(origin).is_ok(), "{origin}");
    }
    for origin in [
        "http://agent.example.org",
        "http://203.0.113.1:3001",
        "http://172.32.0.1",
        "http://0.0.0.0:3001",
        "http://[::]:3001",
        "http://[::ffff:10.8.0.1]",
        "http://169.254.1.1",
        "http://10.1",
        "http://10.8.0.1:0",
        "http://user@10.8.0.1",
        "http://10.8.0.1/path",
        "http://10.8.0.1?query",
        "http://10.8.0.1#fragment",
    ] {
        assert!(validate_server_url(origin).is_err(), "{origin}");
    }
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
