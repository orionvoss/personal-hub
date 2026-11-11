use super::{Credentials, Hosted, blocking};
use crate::modules::mail::providers::{
    MAX_MIME_BYTES, ProviderError, RemoteFolder, RemoteMessage, Result,
};
use ::imap::types::{Flag, NameAttribute};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::json;
use std::{
    io::{Read, Write},
    net::{TcpStream, ToSocketAddrs},
    time::Duration,
};

trait Stream: Read + Write + Send {}
impl<T: Read + Write + Send> Stream for T {}
type Session = ::imap::Session<Box<dyn Stream>>;
pub(crate) struct FolderPage {
    pub(crate) folders: Vec<RemoteFolder>,
}
pub(crate) struct MessagePage {
    pub(crate) ids: Vec<String>,
    pub(crate) next_uid: Option<u32>,
    pub(crate) uid_validity: u32,
}
fn unavailable(_: impl std::fmt::Display) -> ProviderError {
    ProviderError::new("mail_hosted_imap_unavailable")
}
fn folder_name(id: &str) -> Result<String> {
    let name = URL_SAFE_NO_PAD
        .decode(id)
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .ok_or_else(|| ProviderError::new("mail_invalid_folder"))?;
    if name.is_empty() || name.len() > 1024 || name.chars().any(char::is_control) {
        return Err(ProviderError::new("mail_invalid_folder"));
    }
    Ok(name)
}
fn split_id(id: &str) -> Result<(u32, u32, String)> {
    let mut parts = id.splitn(3, ':');
    let validity = parts
        .next()
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|v| *v > 0);
    let uid = parts
        .next()
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|v| *v > 0);
    match (validity, uid, parts.next()) {
        (Some(v), Some(u), Some(f)) => Ok((v, u, folder_name(f)?)),
        _ => Err(ProviderError::new("mail_invalid_remote_id")),
    }
}
impl Hosted {
    fn session(&self, c: &Credentials) -> Result<Session> {
        let addr = (self.config.imap_host.as_str(), self.config.imap_port)
            .to_socket_addrs()
            .map_err(unavailable)?
            .next()
            .ok_or_else(|| unavailable("address"))?;
        let socket =
            TcpStream::connect_timeout(&addr, Duration::from_secs(10)).map_err(unavailable)?;
        socket
            .set_read_timeout(Some(Duration::from_secs(30)))
            .map_err(unavailable)?;
        socket
            .set_write_timeout(Some(Duration::from_secs(30)))
            .map_err(unavailable)?;
        let stream: Box<dyn Stream> = if self.config.imap_tls {
            Box::new(
                native_tls::TlsConnector::new()
                    .map_err(unavailable)?
                    .connect(&self.config.imap_host, socket)
                    .map_err(unavailable)?,
            )
        } else {
            Box::new(socket)
        };
        let mut client = ::imap::Client::new(stream);
        client.read_greeting().map_err(unavailable)?;
        client
            .login(&c.address, &c.password)
            .map_err(|_| ProviderError::new("mail_authorization_required"))
    }
    pub(crate) async fn authorize(&self, c: Credentials) -> Result<()> {
        if !self.allowed_address(&c.address) {
            return Err(ProviderError::new("mail_hosted_address_not_allowed"));
        }
        let own = self.clone();
        blocking(move || {
            let mut s = own.session(&c)?;
            s.noop().map_err(unavailable)?;
            let _ = s.logout();
            Ok(())
        })
        .await
    }
    pub(crate) async fn folders(&self, token: &str) -> Result<FolderPage> {
        let c = Self::credentials(token)?;
        let own = self.clone();
        blocking(move || {
            let mut s = own.session(&c)?;
            let names = s.list(Some(""), Some("*")).map_err(unavailable)?;
            let folders = names
                .iter()
                .filter(|n| !n.attributes().contains(&NameAttribute::NoSelect))
                .map(|n| RemoteFolder {
                    id: URL_SAFE_NO_PAD.encode(n.name()),
                    parent_id: None,
                    name: n.name().to_owned(),
                })
                .collect();
            let _ = s.logout();
            Ok(FolderPage { folders })
        })
        .await
    }
    /// Empty UID ranges are not end-of-mailbox. Pin UIDVALIDITY on subsequent pages.
    pub(crate) async fn page(
        &self,
        token: &str,
        folder: &str,
        start: u32,
        expected_validity: Option<u32>,
    ) -> Result<MessagePage> {
        let c = Self::credentials(token)?;
        let own = self.clone();
        let name = folder_name(folder)?;
        let folder = folder.to_owned();
        blocking(move || {
            let mut s = own.session(&c)?;
            let mb = s.examine(&name).map_err(unavailable)?;
            let validity = mb.uid_validity.ok_or_else(|| unavailable("UIDVALIDITY"))?;
            if expected_validity.is_some_and(|v| v != validity) {
                return Err(ProviderError::new("mail_hosted_mailbox_changed"));
            }
            let highest = mb
                .uid_next
                .ok_or_else(|| unavailable("UIDNEXT"))?
                .saturating_sub(1);
            if start == 0 {
                return Err(ProviderError::new("mail_invalid_cursor"));
            }
            if start > highest {
                let _ = s.logout();
                return Ok(MessagePage {
                    ids: vec![],
                    next_uid: None,
                    uid_validity: validity,
                });
            }
            let end = start.saturating_add(999).min(highest);
            let rows = s
                .uid_fetch(format!("{start}:{end}"), "UID")
                .map_err(unavailable)?;
            let ids = rows
                .iter()
                .filter_map(|r| r.uid)
                .filter(|u| *u >= start && *u <= end)
                .map(|u| format!("{validity}:{u}:{folder}"))
                .collect();
            let _ = s.logout();
            Ok(MessagePage {
                ids,
                next_uid: (end < highest).then(|| end + 1),
                uid_validity: validity,
            })
        })
        .await
    }
    pub(crate) async fn message(&self, token: &str, id: &str) -> Result<RemoteMessage> {
        let c = Self::credentials(token)?;
        let own = self.clone();
        let id = id.to_owned();
        let (validity, uid, name) = split_id(&id)?;
        blocking(move || {
            let mut s = own.session(&c)?;
            let mb = s.examine(&name).map_err(unavailable)?;
            if mb.uid_validity != Some(validity) {
                return Err(ProviderError::new("mail_remote_not_found"));
            }
            let size = s
                .uid_fetch(uid.to_string(), "(UID RFC822.SIZE)")
                .map_err(unavailable)?;
            let size = size
                .iter()
                .find(|r| r.uid == Some(uid))
                .and_then(|r| r.size)
                .ok_or_else(|| ProviderError::new("mail_remote_not_found"))?;
            if size as usize > MAX_MIME_BYTES {
                return Err(ProviderError::new("mail_remote_content_too_large"));
            }
            let rows = s
                .uid_fetch(uid.to_string(), "(UID FLAGS INTERNALDATE BODY.PEEK[])")
                .map_err(unavailable)?;
            let row = rows
                .iter()
                .find(|r| r.uid == Some(uid))
                .ok_or_else(|| ProviderError::new("mail_remote_not_found"))?;
            let bytes = row
                .body()
                .ok_or_else(|| ProviderError::new("mail_content_incomplete"))?;
            if bytes.len() > MAX_MIME_BYTES {
                return Err(ProviderError::new("mail_remote_content_too_large"));
            }
            let folder = URL_SAFE_NO_PAD.encode(&name);
            let flags = row
                .flags()
                .iter()
                .map(|f| format!("{f:?}"))
                .collect::<Vec<_>>();
            let mut remote = RemoteMessage {
                id,
                folder_id: folder.clone(),
                folder_ids: vec![folder],
                thread_id: None,
                subject: String::new(),
                from: None,
                to: vec![],
                cc: vec![],
                bcc: vec![],
                reply_to: vec![],
                received_at: row.internal_date().map(|d| d.to_rfc3339()),
                sent_at: None,
                is_read: row.flags().contains(&Flag::Seen),
                is_draft: row.flags().contains(&Flag::Draft),
                remote_revision: Some(crate::modules::mail::storage::hash_bytes(
                    serde_json::to_string(&(validity, uid, &flags))
                        .unwrap_or_default()
                        .as_bytes(),
                )),
                body_text: String::new(),
                body_html: String::new(),
                raw: json!({"uid_validity":validity,"uid":uid,"mailbox":name,"flags":flags}),
                mime: None,
                attachments: vec![],
            };
            crate::modules::mail::providers::mime::hydrate(bytes, &mut remote)?;
            if let Some(parsed) = mail_parser::MessageParser::default().parse(bytes) {
                remote.sent_at = parsed.date().map(|v| v.to_rfc3339());
            }
            let _ = s.logout();
            Ok(remote)
        })
        .await
    }
    pub(crate) async fn set_read(&self, token: &str, id: &str, read: bool) -> Result<()> {
        let c = Self::credentials(token)?;
        let own = self.clone();
        let (v, u, n) = split_id(id)?;
        blocking(move || {
            let mut s = own.session(&c)?;
            if s.select(&n).map_err(unavailable)?.uid_validity != Some(v) {
                return Err(ProviderError::new("mail_remote_not_found"));
            }
            s.uid_store(
                u.to_string(),
                if read {
                    "+FLAGS.SILENT (\\Seen)"
                } else {
                    "-FLAGS.SILENT (\\Seen)"
                },
            )
            .map_err(|e| unavailable(e).uncertain())?;
            let _ = s.logout();
            Ok(())
        })
        .await
    }
    pub(crate) async fn move_message(&self, token: &str, id: &str, folder: &str) -> Result<()> {
        let c = Self::credentials(token)?;
        let own = self.clone();
        let (v, u, n) = split_id(id)?;
        let target = folder_name(folder)?;
        blocking(move || {
            let mut s = own.session(&c)?;
            if s.select(&n).map_err(unavailable)?.uid_validity != Some(v) {
                return Err(ProviderError::new("mail_remote_not_found"));
            }
            s.uid_mv(u.to_string(), &target)
                .map_err(|e| unavailable(e).uncertain())?;
            let _ = s.logout();
            Ok(())
        })
        .await
    }
    pub(crate) async fn delete(&self, token: &str, id: &str) -> Result<()> {
        self.move_message(token, id, &URL_SAFE_NO_PAD.encode("Trash"))
            .await
    }
}
