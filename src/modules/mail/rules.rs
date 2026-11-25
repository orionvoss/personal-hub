//! Pure validation and transitions shared by commands, conflicts and backup replay.
use super::{
    AccountData, Action, Address, BlobRef, ContextView, Data, DraftData, FolderData, Kind, Link,
    Local, MessageData, OperationData, Provider, Snapshot,
};
use crate::core::identity::valid_id;
use std::collections::BTreeSet;

/// Receipt-selected rule semantics; never part of a public request or snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i64)]
pub(crate) enum RuleVersion {
    ToRequired = 1,
    AnyRecipient = 2,
    MultiProvider = 3,
}

impl RuleVersion {
    pub(crate) const CURRENT: Self = Self::MultiProvider;
}

impl TryFrom<i64> for RuleVersion {
    type Error = &'static str;

    fn try_from(value: i64) -> Result<Self, Self::Error> {
        match value {
            1 => Ok(Self::ToRequired),
            2 => Ok(Self::AnyRecipient),
            3 => Ok(Self::MultiProvider),
            _ => Err("invalid_mail_rule_version"),
        }
    }
}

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

pub(super) fn account<'a>(
    ctx: &'a ContextView<'_>,
    id: &str,
) -> Result<&'a AccountData, &'static str> {
    match ctx
        .objects
        .get(id)
        .filter(|s| !s.deleted)
        .and_then(|s| s.data.as_ref())
    {
        Some(Data::Account(d)) => Ok(d),
        _ => Err("mail_account_not_found"),
    }
}

pub(super) fn message<'a>(
    ctx: &'a ContextView<'_>,
    id: &str,
    version: i64,
    account_id: &str,
) -> Result<&'a MessageData, &'static str> {
    let s = ctx
        .objects
        .get(id)
        .filter(|s| !s.deleted && s.version == version)
        .ok_or("mail_source_changed")?;
    match &s.data {
        Some(Data::Message(d)) if d.account_id == account_id && !d.remote_missing => Ok(d),
        _ => Err("mail_source_unavailable"),
    }
}

pub(super) fn validate_draft(
    d: &DraftData,
    ctx: &ContextView<'_>,
    sending: bool,
    rules: RuleVersion,
) -> Result<(), &'static str> {
    let a = account(ctx, &d.account_id)?;
    if a.provider == Provider::CloudMail
        && (!d.cc.is_empty() || !d.bcc.is_empty() || d.mode == "reply_all")
    {
        return Err("mail_capability_unavailable");
    }
    let no_recipient = match rules {
        RuleVersion::ToRequired => d.to.is_empty(),
        RuleVersion::AnyRecipient | RuleVersion::MultiProvider => {
            d.to.is_empty() && d.cc.is_empty() && d.bcc.is_empty()
        }
    };
    if sending && no_recipient {
        return Err("mail_recipient_required");
    }
    if let Some(id) = &d.source_message_id {
        let Some(Data::Message(m)) = ctx
            .objects
            .get(id)
            .filter(|s| !s.deleted)
            .and_then(|s| s.data.as_ref())
        else {
            return Err("mail_source_unavailable");
        };
        if m.account_id != d.account_id || m.remote_missing {
            return Err("mail_source_unavailable");
        }
    }
    if d.attachments
        .iter()
        .any(|a| ctx.blobs.get(&a.hash) != Some(&a.bytes))
    {
        return Err("mail_attachment_unavailable");
    }
    Ok(())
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
            (Kind::Draft, Some(Data::Draft(d))) => d.valid(),
            (Kind::Operation, Some(Data::Operation(d))) => d.valid(),
            _ => false,
        }
    }

    pub(crate) fn account_id(&self) -> Option<&str> {
        match self.data.as_ref()? {
            Data::Account(_) => Some(&self.id),
            Data::Folder(d) => Some(&d.account_id),
            Data::Message(d) => Some(&d.account_id),
            Data::Draft(d) => Some(&d.account_id),
            Data::Operation(d) => Some(&d.account_id),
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
            Some(Data::Draft(d)) => d
                .attachments
                .iter()
                .map(|a| BlobRef {
                    hash: a.hash.clone(),
                    bytes: a.bytes,
                })
                .collect(),
            Some(Data::Operation(d)) => d
                .frozen_draft
                .iter()
                .flat_map(|d| {
                    d.attachments.iter().map(|a| BlobRef {
                        hash: a.hash.clone(),
                        bytes: a.bytes,
                    })
                })
                .chain(d.base_message.iter().flat_map(|d| {
                    d.body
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
        !self.label.is_empty()
            && line(&self.label, 256)
            && line(&self.config_id, 2048)
            && match self.provider {
                Provider::Graph => self.config_id == "graph",
                Provider::Gmail => self.config_id == "gmail",
                Provider::Hosted => self.config_id == "hosted",
                Provider::CloudMail => url(&self.config_id),
            }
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
            && line(&self.display_name, 1024)
    }
}

impl MessageData {
    pub(crate) fn valid(&self) -> bool {
        valid_id(&self.account_id)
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
                    && (!a.complete || a.blob.is_some())
            })
            && (!self.content_complete
                || (self.body.is_some()
                    && self.raw.is_some()
                    && self.attachments.iter().all(|a| a.complete)))
    }
}

impl DraftData {
    pub(crate) fn valid(&self) -> bool {
        valid_id(&self.account_id)
            && matches!(
                self.mode.as_str(),
                "new" | "reply" | "reply_all" | "forward"
            )
            && (self.mode == "new") == self.source_message_id.is_none()
            && self.source_message_id.as_ref().is_none_or(|s| valid_id(s))
            && addresses(&self.to)
            && addresses(&self.cc)
            && addresses(&self.bcc)
            && self.to.len() + self.cc.len() + self.bcc.len() <= 100
            && line(&self.subject, 1024)
            && text(&self.body_text, 64 * 1024)
            && self.attachments.len() <= 10
            && self.attachments.iter().all(|a| {
                hash(&a.hash)
                    && !a.name.is_empty()
                    && line(&a.name, 255)
                    && line(&a.content_type, 255)
                    && a.bytes <= 2 * 1024 * 1024
            })
            && tags(&self.tags)
            && links(&self.links)
    }
}

impl Action {
    pub(crate) fn valid(&self) -> bool {
        match self {
            Self::Sync {} => true,
            Self::SaveDraft {
                draft_id,
                draft_version,
            } => valid_id(draft_id) && *draft_version > 0,
            Self::Send {
                draft_id,
                draft_version,
                retry_of,
                duplicate_warning_ack,
            } => {
                valid_id(draft_id)
                    && *draft_version > 0
                    && retry_of.as_ref().is_none_or(|s| valid_id(s))
                    && (retry_of.is_some() || !*duplicate_warning_ack)
            }
            Self::SetRead {
                message_id,
                source_version,
                ..
            }
            | Self::Delete {
                message_id,
                source_version,
            } => valid_id(message_id) && *source_version > 0,
            Self::Move {
                message_id,
                source_version,
                folder_id,
            } => valid_id(message_id) && *source_version > 0 && valid_id(folder_id),
        }
    }
}

impl OperationData {
    pub(crate) fn valid(&self) -> bool {
        valid_id(&self.account_id)
            && valid_id(&self.actor_id)
            && self.action.valid()
            && matches!(
                self.phase.as_str(),
                "initial"
                    | "preparing"
                    | "remote_draft"
                    | "attachments"
                    | "dispatch"
                    | "accepted"
                    | "smtp_queued"
                    | "smtp_deferred"
                    | "smtp_partial_failure"
                    | "smtp_delivered"
                    | "smtp_failed"
                    | "smtp_unobserved"
                    | "done"
            )
            && self
                .frozen_draft
                .as_ref()
                .is_none_or(|d| d.valid() && d.account_id == self.account_id)
            && self
                .base_message
                .as_ref()
                .is_none_or(|m| m.valid() && m.account_id == self.account_id)
            && matches!(self.action, Action::Send { .. } | Action::SaveDraft { .. })
                == self.frozen_draft.is_some()
            && self.remote_draft_id.as_ref().is_none_or(|s| remote(s))
            && self.remote_ids.len() <= 100
            && self.remote_ids.iter().all(|s| remote(s))
            && error(&self.error)
    }
}
