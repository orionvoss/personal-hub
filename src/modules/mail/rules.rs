//! Pure validation and transitions shared by commands, conflicts and backup replay.
use super::{
    AccountData, Address, AttachmentAvailability, BlobRef, Data, FolderData, Kind, Link, Local,
    MessageData, Snapshot,
};
use crate::core::identity::valid_id;
use std::collections::BTreeSet;

pub(crate) fn hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn text(value: &str, max: usize) -> bool {
    value.len() <= max && !value.contains('\0')
}

pub(super) fn line(value: &str, max: usize) -> bool {
    text(value, max) && !value.chars().any(char::is_control)
}

fn remote(value: &str) -> bool {
    !value.is_empty() && line(value, 4096)
}

fn error(value: &Option<String>) -> bool {
    value.as_ref().is_none_or(|s| {
        !s.is_empty() && s.len() <= 80 && s.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
    })
}

fn instant(value: &Option<String>) -> bool {
    value
        .as_ref()
        .is_none_or(|s| chrono::DateTime::parse_from_rfc3339(s).is_ok())
}

fn address(value: &Address) -> bool {
    line(&value.name, 512)
        && !value.address.is_empty()
        && line(&value.address, 320)
        && value.address.contains('@')
}

fn addresses(value: &[Address]) -> bool {
    value.len() <= 100 && value.iter().all(address)
}

fn tags(value: &[String]) -> bool {
    value.len() <= 32
        && value.iter().all(|s| !s.is_empty() && line(s, 64))
        && value.iter().collect::<BTreeSet<_>>().len() == value.len()
}

fn links(value: &[Link]) -> bool {
    value.len() <= 32
        && value.iter().all(|s| {
            valid_id(&s.id)
                && matches!(
                    s.kind.as_str(),
                    "todo" | "project" | "event" | "finance" | "material" | "mail"
                )
        })
        && value
            .iter()
            .map(|s| (&s.kind, &s.id))
            .collect::<BTreeSet<_>>()
            .len()
            == value.len()
}

fn url(value: &str) -> bool {
    reqwest::Url::parse(value).is_ok_and(|u| {
        matches!(u.scheme(), "https" | "http")
            && u.host_str().is_some()
            && u.username().is_empty()
            && u.password().is_none()
    })
}

impl Snapshot {
    pub(crate) fn valid(&self) -> bool {
        if !valid_id(&self.id) || self.version < 1 {
            return false;
        }
        if self.deleted {
            return self.data.is_none();
        }
        match (&self.kind, &self.data) {
            (Kind::Account, Some(Data::Account(d))) => d.valid(),
            (Kind::Folder, Some(Data::Folder(d))) => d.valid(),
            (Kind::Message, Some(Data::Message(d))) => d.valid(),
            _ => false,
        }
    }

    pub(crate) fn account_id(&self) -> Option<&str> {
        match self.data.as_ref()? {
            Data::Account(_) => Some(&self.id),
            Data::Folder(d) => Some(&d.account_id),
            Data::Message(d) => Some(&d.account_id),
        }
    }

    pub(crate) fn blob_refs(&self) -> Vec<BlobRef> {
        match &self.data {
            Some(Data::Message(d)) => d
                .body
                .iter()
                .chain(d.raw.iter())
                .chain(d.mime.iter())
                .cloned()
                .chain(d.attachments.iter().filter_map(|a| {
                    a.blob.as_ref().map(|h| BlobRef {
                        hash: h.clone(),
                        bytes: a.byte_length,
                    })
                }))
                .collect(),
            _ => vec![],
        }
    }
}

impl Local {
    pub(crate) fn valid(&self) -> bool {
        tags(&self.tags) && links(&self.links)
    }
}

impl BlobRef {
    pub(crate) fn valid(&self) -> bool {
        hash(&self.hash) && self.bytes <= 32 * 1024 * 1024
    }
}

impl AccountData {
    pub(crate) fn valid(&self) -> bool {
        if self.provider == super::Provider::Cloudflare
            && !(self
                .address
                .as_ref()
                .is_some_and(|a| valid_address(a) && *a == a.to_ascii_lowercase())
                && self.address == self.remote_id
                && (self.status == "ready" || self.status == "disconnected" && !self.enabled))
        {
            return false;
        }
        !self.label.is_empty()
            && line(&self.label, 256)
            && line(&self.config_id, 2048)
            && self.config_id == self.provider.as_str()
            && self.remote_id.as_ref().is_none_or(|s| remote(s))
            && self.address.as_ref().is_none_or(|s| line(s, 320))
            && matches!(
                self.status.as_str(),
                "authorization_required" | "ready" | "expired" | "error" | "disconnected"
            )
            && error(&self.error)
            && instant(&self.last_sync_at)
    }
}

impl FolderData {
    pub(crate) fn valid(&self) -> bool {
        valid_id(&self.account_id)
            && remote(&self.remote_id)
            && self.parent_remote_id.as_ref().is_none_or(|s| remote(s))
            && self
                .well_known_name
                .as_deref()
                .is_none_or(|name| super::providers::graph::SYSTEM_FOLDERS.contains(&name))
            && line(&self.display_name, 1024)
    }
}

impl MessageData {
    pub(crate) fn valid(&self) -> bool {
        valid_id(&self.account_id)
            && self.trashed_at.is_none_or(|t| t > 0)
            && remote(&self.remote_id)
            && self.folder_ids.len() <= 200
            && self.thread_id.as_ref().is_none_or(|s| remote(s))
            && self.folder_ids.iter().all(|s| valid_id(s))
            && self.folder_ids.iter().collect::<BTreeSet<_>>().len() == self.folder_ids.len()
            && self.remote_revision.as_ref().is_none_or(|s| line(s, 4096))
            && text(&self.subject, 4096)
            && self.from.as_ref().is_none_or(address)
            && addresses(&self.to)
            && addresses(&self.cc)
            && addresses(&self.reply_to)
            && addresses(&self.bcc)
            && instant(&self.received_at)
            && instant(&self.sent_at)
            && self.local.valid()
            && error(&self.content_error)
            && [&self.body, &self.raw, &self.mime]
                .iter()
                .all(|r| r.as_ref().is_none_or(|v| v.valid()))
            && self.attachments.len() <= 100
            && self.attachments.iter().all(|a| {
                remote(&a.remote_id)
                    && line(&a.name, 1024)
                    && line(&a.content_type, 255)
                    && a.blob.as_ref().is_none_or(|h| hash(h))
                    && a.reference_url.as_ref().is_none_or(|s| url(s))
                    && ((a.availability == AttachmentAvailability::Stored) == a.blob.is_some())
            })
            && (!self.content_complete
                || (self.body.is_some()
                    && self.raw.is_some()
                    && self
                        .attachments
                        .iter()
                        .all(|a| a.availability == AttachmentAvailability::Stored)))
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
