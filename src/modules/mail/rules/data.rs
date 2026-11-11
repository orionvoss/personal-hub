use super::{address, addresses, error, hash, instant, line, links, remote, tags, text, url};
use crate::{core::identity::valid_id, modules::mail::model::*};
use std::collections::BTreeSet;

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
