use super::{Credentials, Hosted, blocking};
use crate::modules::mail::providers::{ProviderError, Result};
use serde_json::Value;
use std::{
    io::{Read, Write},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Delivery {
    Queued,
    Deferred,
    PartialFailure,
    Delivered,
    Failed,
    Unobserved,
}

impl Hosted {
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
        let mut child = Command::new(&self.config.binary)
            .arg("-config")
            .arg(&self.config.config_file)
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
        // Read concurrently: pipe capacity must not deadlock a bounded queue JSON response.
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
            own.retain_queue_results(&name)?;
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

    // Mox's official dynamic configuration is an editable sconf file. Only insert
    // one documented retention property in the newly Hub-owned account stanza.
    // Refuse an observed concurrent change and only roll back our exact bytes.
    // Administrators must serialize manual config edits with Hub provisioning.
    fn retain_queue_results(&self, account: &str) -> Result<()> {
        let path = self
            .config
            .config_file
            .parent()
            .ok_or_else(|| ProviderError::new("mail_hosted_configuration"))?
            .join("domains.conf");
        let original = std::fs::read_to_string(&path)
            .map_err(|_| ProviderError::new("mail_hosted_configuration"))?;
        let marker = format!("\t{account}:\n");
        let accounts = original
            .find("\nAccounts:\n")
            .or_else(|| original.starts_with("Accounts:\n").then_some(0))
            .ok_or_else(|| ProviderError::new("mail_hosted_configuration"))?;
        let begin = original[accounts..]
            .find(&marker)
            .map(|v| accounts + v + marker.len())
            .ok_or_else(|| ProviderError::new("mail_hosted_configuration"))?;
        let end = original[begin..]
            .find("\n\t")
            .and_then(|_| {
                original[begin..]
                    .lines()
                    .scan(begin, |pos, line| {
                        let here = *pos;
                        *pos += line.len() + 1;
                        Some((here, line))
                    })
                    .find(|(_, l)| {
                        !l.trim().is_empty()
                            && !l.trim_start().starts_with('#')
                            && (!l.starts_with('\t')
                                || (l.starts_with('\t') && !l.starts_with("\t\t")))
                    })
            })
            .map_or(original.len(), |(i, _)| i);
        if original[begin..end].contains("KeepRetiredMessagePeriod:") {
            return Ok(());
        }
        let updated = format!(
            "{}\t\tKeepRetiredMessagePeriod: 720h\n{}",
            &original[..begin],
            &original[begin..]
        );
        let mut temp = tempfile::NamedTempFile::new_in(
            path.parent()
                .ok_or_else(|| ProviderError::new("mail_hosted_configuration"))?,
        )
        .map_err(|_| ProviderError::new("mail_hosted_configuration"))?;
        temp.write_all(updated.as_bytes())
            .and_then(|_| temp.as_file().sync_all())
            .map_err(|_| ProviderError::new("mail_hosted_configuration"))?;
        let metadata = std::fs::metadata(&path)
            .map_err(|_| ProviderError::new("mail_hosted_configuration"))?;
        preserve_permissions(temp.as_file(), &metadata)?;
        if std::fs::read_to_string(&path).ok().as_deref() != Some(&original) {
            return Err(ProviderError::new("mail_hosted_configuration_changed"));
        }
        temp.persist(&path)
            .map_err(|_| ProviderError::new("mail_hosted_configuration"))?;
        if !matches!(self.control(&["config", "test"], None), Ok((true, _))) {
            if std::fs::read_to_string(&path).ok().as_deref() == Some(&updated) {
                let mut restore = tempfile::NamedTempFile::new_in(
                    path.parent()
                        .ok_or_else(|| ProviderError::new("mail_hosted_configuration"))?,
                )
                .map_err(|_| ProviderError::new("mail_hosted_configuration"))?;
                restore
                    .write_all(original.as_bytes())
                    .and_then(|_| restore.as_file().sync_all())
                    .map_err(|_| ProviderError::new("mail_hosted_configuration"))?;
                preserve_permissions(restore.as_file(), &metadata)?;
                restore
                    .persist(&path)
                    .map_err(|_| ProviderError::new("mail_hosted_configuration"))?;
                std::fs::File::open(
                    path.parent()
                        .ok_or_else(|| ProviderError::new("mail_hosted_configuration"))?,
                )
                .and_then(|f| f.sync_all())
                .map_err(|_| ProviderError::new("mail_hosted_configuration"))?;
            }
            return Err(ProviderError::new("mail_hosted_configuration"));
        }
        std::fs::File::open(
            path.parent()
                .ok_or_else(|| ProviderError::new("mail_hosted_configuration"))?,
        )
        .and_then(|f| f.sync_all())
        .map_err(|_| ProviderError::new("mail_hosted_configuration"))?;
        Ok(())
    }

    pub(crate) async fn delivery(&self, ids: &[String]) -> Result<Delivery> {
        let own = self.clone();
        let ids = ids.to_vec();
        blocking(move || {
            if ids.is_empty() {
                return Ok(Delivery::Unobserved);
            }
            let mut pending = false;
            let mut deferred = false;
            let mut failed = false;
            let mut unobserved = false;
            for id in ids {
                let id = id
                    .strip_prefix("queue:")
                    .and_then(|s| s.parse::<u64>().ok())
                    .filter(|id| *id > 0)
                    .ok_or_else(|| ProviderError::new("mail_invalid_remote_id"))?
                    .to_string();
                let retired = own.control(&["queue", "retired", "print", &id], None)?;
                if retired.0 {
                    let value: Value = serde_json::from_slice(&retired.1)
                        .map_err(|_| ProviderError::new("mail_hosted_queue_invalid"))?;
                    match value["Success"].as_bool() {
                        Some(false) => failed = true,
                        Some(true) => {}
                        None => return Err(ProviderError::new("mail_hosted_queue_invalid")),
                    }
                } else {
                    let live = own.control(&["queue", "list", "-ids", &id], None)?;
                    if !live.0 {
                        return Err(ProviderError::new("mail_hosted_queue_unavailable"));
                    }
                    let text = String::from_utf8_lossy(&live.1);
                    let row = text
                        .lines()
                        .find(|line| line.split_whitespace().next() == Some(id.as_str()));
                    if let Some(row) = row {
                        pending = true;
                        deferred |= !row.ends_with("error \"\"");
                    } else {
                        unobserved = true;
                    }
                }
            }
            Ok(if failed && (pending || unobserved) {
                Delivery::PartialFailure
            } else if deferred {
                Delivery::Deferred
            } else if pending {
                Delivery::Queued
            } else if unobserved {
                Delivery::Unobserved
            } else if failed {
                Delivery::Failed
            } else {
                Delivery::Delivered
            })
        })
        .await
    }
}

fn preserve_permissions(file: &std::fs::File, metadata: &std::fs::Metadata) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let current = file
            .metadata()
            .map_err(|_| ProviderError::new("mail_hosted_configuration"))?;
        if current.uid() != metadata.uid() || current.gid() != metadata.gid() {
            rustix::fs::fchown(
                file,
                Some(rustix::process::Uid::from_raw(metadata.uid())),
                Some(rustix::process::Gid::from_raw(metadata.gid())),
            )
            .map_err(|_| ProviderError::new("mail_hosted_configuration_permissions"))?;
        }
    }
    file.set_permissions(metadata.permissions())
        .and_then(|_| file.sync_all())
        .map_err(|_| ProviderError::new("mail_hosted_configuration"))
}
