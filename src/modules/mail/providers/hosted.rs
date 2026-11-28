//! Mox mailbox configuration and account provisioning through its control socket.
use super::{ProviderError, Result};
use crate::modules::mail::config::{Config, HostedConfig};
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Credentials {
    pub(crate) address: String,
    pub(crate) password: String,
}

#[derive(Clone)]
pub(crate) struct Hosted {
    pub(super) config: HostedConfig,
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

pub(super) async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|_| ProviderError::new("mail_hosted_worker_failed"))?
}

impl Hosted {
    pub(crate) fn new(config: &Config) -> Result<Self> {
        let hosted = config
            .hosted
            .clone()
            .ok_or_else(|| ProviderError::new("mail_hosted_not_configured"))?;
        Ok(Self { config: hosted })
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

    pub(crate) async fn check_address_available(
        &self,
        account_id: &str,
        address: &str,
    ) -> Result<()> {
        if !self.allowed_address(address) {
            return Err(ProviderError::new("mail_hosted_address_not_allowed"));
        }
        let own = self.clone();
        let address = address.to_owned();
        let name = format!(
            "hub_{}",
            &crate::modules::mail::storage::hash_bytes(account_id.as_bytes())[..32]
        );
        blocking(move || {
            let lookup = own.control(&["config", "address", "account", &address], None)?;
            if lookup.0 && String::from_utf8_lossy(&lookup.1).trim() != name {
                return Err(ProviderError::new("mail_hosted_address_in_use"));
            }
            Ok(())
        })
        .await
    }

    /// Never invoke a shell or return raw Mox output to HTTP/logs.
    fn control(&self, args: &[&str], input: Option<&str>) -> Result<(bool, Vec<u8>)> {
        let control = self
            .config
            .control
            .as_ref()
            .ok_or_else(|| ProviderError::new("mail_hosted_provisioning_unavailable"))?;
        let mut child = Command::new(&control.binary)
            .arg("-config")
            .arg(&control.config_file)
            .args(args)
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| ProviderError::new("mail_hosted_control_unavailable"))?;
        if let Some(input) = input {
            let result = child
                .stdin
                .take()
                .ok_or_else(|| ProviderError::new("mail_hosted_control_failed"))?
                .write_all(input.as_bytes());
            if result.is_err() {
                let _ = child.kill();
                let _ = child.wait();
                return Err(ProviderError::new("mail_hosted_control_failed"));
            }
        }
        // Read concurrently: pipe capacity must not deadlock a bounded control response.
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| ProviderError::new("mail_hosted_control_failed"))?;
        let reader = std::thread::spawn(move || {
            let mut bytes = vec![];
            stdout
                .take(1024 * 1024 + 1)
                .read_to_end(&mut bytes)
                .map(|_| bytes)
        });
        let deadline = Instant::now() + Duration::from_secs(15);
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10))
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = reader.join();
                    return Err(ProviderError::new("mail_hosted_control_failed"));
                }
            }
        };
        let bytes = reader
            .join()
            .ok()
            .and_then(|r| r.ok())
            .ok_or_else(|| ProviderError::new("mail_hosted_control_failed"))?;
        if bytes.len() > 1024 * 1024 {
            return Err(ProviderError::new("mail_hosted_control_limit"));
        }
        Ok((status.success(), bytes))
    }

    pub(crate) async fn provision(&self, account_id: &str, c: Credentials) -> Result<()> {
        if !self.allowed_address(&c.address) {
            return Err(ProviderError::new("mail_hosted_address_not_allowed"));
        }
        let own = self.clone();
        let name = format!(
            "hub_{}",
            &crate::modules::mail::storage::hash_bytes(account_id.as_bytes())[..32]
        );
        blocking(move || {
            static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
            let _lock = LOCK
                .lock()
                .map_err(|_| ProviderError::new("mail_hosted_control_failed"))?;
            let lookup = own.control(&["config", "address", "account", &c.address], None)?;
            if lookup.0 {
                if String::from_utf8_lossy(&lookup.1).trim() != name {
                    return Err(ProviderError::new("mail_hosted_address_in_use"));
                }
            } else {
                let added = own.control(&["config", "account", "add", &name, &c.address], None)?;
                if !added.0 {
                    return Err(ProviderError::new("mail_hosted_provision_failed"));
                }
            }
            if !own
                .control(
                    &["setaccountpassword", &name],
                    Some(&format!("{}\n", c.password)),
                )?
                .0
            {
                return Err(ProviderError::new("mail_hosted_provision_failed"));
            }
            Ok(())
        })
        .await
    }
}
