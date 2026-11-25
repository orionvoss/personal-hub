//! Mox owns SMTP, canonical MIME, mailbox state and its durable queue.
use super::{Address, Draft, DraftMode, ProviderError, Result, SendAccepted, http_receive};
use crate::modules::mail::config::{Config, HostedConfig};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Delivery {
    Queued,
    Deferred,
    PartialFailure,
    Delivered,
    Failed,
    Unobserved,
}

#[derive(Clone)]
pub(crate) struct Hosted {
    pub(super) config: HostedConfig,
    client: reqwest::Client,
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
        let client = reqwest::Client::builder()
            .tls_backend_native()
            .tls_version_min(reqwest::tls::Version::TLS_1_2)
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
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

    pub(crate) async fn send(
        &self,
        token: &str,
        mode: DraftMode<'_>,
        draft: Draft,
        operation_id: &str,
    ) -> Result<SendAccepted> {
        draft.validate()?;
        let c = Self::credentials(token)?;
        let mut references = vec![];
        if let DraftMode::Reply(id) | DraftMode::ReplyAll(id) | DraftMode::Forward(id) = mode {
            let source = self.message(token, id).await?;
            if let Some(bytes) = source.mime.as_ref()
                && let Some(m) = mail_parser::MessageParser::default().parse(bytes)
                && let Some(id) = m.message_id()
            {
                references.push(format!("<{}>", id.trim_matches(['<', '>'])));
            }
        }
        let addresses = |values: &[Address]| {
            values
                .iter()
                .map(|a| json!({"Name":a.name,"Address":a.address}))
                .collect::<Vec<_>>()
        };
        let domain = c
            .address
            .rsplit_once('@')
            .map(|(_, d)| d)
            .ok_or_else(|| ProviderError::new("mail_invalid_credentials"))?;
        let request = json!({"From":[{"Address":c.address}],"To":addresses(&draft.to),"CC":addresses(&draft.cc),"BCC":addresses(&draft.bcc),"Subject":draft.subject,
            "Text":if draft.body_text.is_empty(){"\n"}else{&draft.body_text},"HTML":draft.body_html,"SaveSent":true,"References":references,
            "MessageID":format!("<hub-{}@{}>",crate::modules::mail::storage::hash_bytes(operation_id.as_bytes()),domain),
            "Extra":{"HubOperation":operation_id}});
        let mut url = self.config.webapi_base.clone();
        url.path_segments_mut()
            .map_err(|_| ProviderError::new("mail_hosted_configuration"))?
            .pop_if_empty()
            .push("Send");
        // Mox's urlencoded parser has Go's 10MiB form limit. Its documented
        // multipart file parts spool attachments instead of inflating JSON with
        // base64. Move the actual bytes into the request rather than cloning.
        let mut form = reqwest::multipart::Form::new().text("request", request.to_string());
        for attachment in draft.attachments {
            let part = reqwest::multipart::Part::bytes(attachment.bytes)
                .file_name(attachment.name)
                .mime_str(&attachment.content_type)
                .map_err(|_| ProviderError::new("mail_invalid_attachment"))?;
            form = form.part("attachedfile", part);
        }
        let response = http_receive(
            self.client
                .post(url)
                .basic_auth(&c.address, Some(&c.password))
                .multipart(form),
            128 * 1024,
            true,
        )
        .await?
        .json(true)?;
        let submissions = response["Submissions"]
            .as_array()
            .ok_or_else(|| ProviderError::new("mail_invalid_remote_response").uncertain())?;
        let mut ids = Vec::new();
        for submission in submissions {
            let id = submission["QueueMsgID"]
                .as_u64()
                .filter(|v| *v > 0)
                .ok_or_else(|| ProviderError::new("mail_invalid_remote_response").uncertain())?;
            ids.push(format!("queue:{id}"));
        }
        if ids.is_empty() {
            return Err(ProviderError::new("mail_invalid_remote_response").uncertain());
        }
        Ok(SendAccepted { remote_ids: ids })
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
