use super::model::*;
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
fn line(value: &str, max: usize) -> bool {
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
            && self.folder_ids.iter().all(|s| valid_id(s))
            && self.folder_ids.iter().collect::<BTreeSet<_>>().len() == self.folder_ids.len()
            && self.remote_revision.as_ref().is_none_or(|s| line(s, 4096))
            && text(&self.subject, 4096)
            && self.from.as_ref().is_none_or(address)
            && addresses(&self.to)
            && addresses(&self.cc)
            && addresses(&self.reply_to)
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
impl Mutation {
    pub(crate) fn normalize(&mut self) -> Result<(), &'static str> {
        if !valid_id(&self.request_id) || !valid_id(&self.mail_object_id) || self.base_version < 0 {
            return Err("invalid_mail_mutation");
        }
        let good = match &self.operation {
            Operation::CreateAccount {
                provider,
                config_id,
                label,
            } => {
                self.base_version == 0
                    && AccountData {
                        provider: *provider,
                        config_id: config_id.clone(),
                        label: label.clone(),
                        enabled: true,
                        remote_id: None,
                        address: None,
                        status: "authorization_required".into(),
                        error: None,
                        last_sync_at: None,
                    }
                    .valid()
            }
            Operation::UpdateAccount { label, .. } => !label.is_empty() && line(label, 256),
            Operation::CreateDraft { data } => self.base_version == 0 && data.valid(),
            Operation::ReplaceDraft { data } => data.valid(),
            Operation::Annotate { local } => local.valid(),
            Operation::Queue { account_id, action } => {
                self.base_version == 0 && valid_id(account_id) && action.valid()
            }
            Operation::Resolve { resolution } => matches!(
                resolution.as_str(),
                "mark_sent" | "mark_not_sent" | "cancel"
            ),
            Operation::DeleteDraft {} | Operation::Execute {} => true,
        };
        if good {
            Ok(())
        } else {
            Err("invalid_mail_mutation")
        }
    }
    pub(crate) fn apply(
        &self,
        current: Option<&Snapshot>,
        ctx: &Context,
    ) -> Result<Snapshot, &'static str> {
        if current.is_some_and(|s| s.deleted) {
            return Err("mail_object_deleted");
        }
        if current.is_some_and(|s| s.id != self.mail_object_id)
            || current.map_or(0, |s| s.version) != self.base_version
        {
            return Err("version_conflict");
        }
        let create = matches!(
            self.operation,
            Operation::CreateAccount { .. }
                | Operation::CreateDraft { .. }
                | Operation::Queue { .. }
        );
        if create == current.is_some() {
            return Err("version_conflict");
        }
        let (kind, data) = match &self.operation {
            Operation::CreateAccount {
                provider,
                config_id,
                label,
            } => (
                Kind::Account,
                Some(Data::Account(AccountData {
                    provider: *provider,
                    config_id: config_id.clone(),
                    label: label.clone(),
                    enabled: true,
                    remote_id: None,
                    address: None,
                    status: "authorization_required".into(),
                    error: None,
                    last_sync_at: None,
                })),
            ),
            Operation::UpdateAccount { label, enabled } => {
                let Some(Data::Account(d)) = current.and_then(|s| s.data.as_ref()) else {
                    return Err("mail_kind_mismatch");
                };
                let mut d = d.clone();
                d.label = label.clone();
                d.enabled = *enabled;
                (Kind::Account, Some(Data::Account(d)))
            }
            Operation::CreateDraft { data } | Operation::ReplaceDraft { data } => {
                if current.is_some_and(|s| s.kind != Kind::Draft) {
                    return Err("mail_kind_mismatch");
                }
                if current.is_some_and(|s| s.account_id() != Some(data.account_id.as_str())) {
                    return Err("mail_account_mismatch");
                }
                validate_draft(data, ctx, false)?;
                (Kind::Draft, Some(Data::Draft(data.clone())))
            }
            Operation::DeleteDraft {} => {
                if !current.is_some_and(|s| s.kind == Kind::Draft) {
                    return Err("mail_kind_mismatch");
                }
                (Kind::Draft, None)
            }
            Operation::Annotate { local } => {
                let Some(Data::Message(d)) = current.and_then(|s| s.data.as_ref()) else {
                    return Err("mail_kind_mismatch");
                };
                let mut d = d.clone();
                d.local = local.clone();
                (Kind::Message, Some(Data::Message(d)))
            }
            Operation::Queue { account_id, action } => {
                let account = account(ctx, account_id)?;
                if !account.enabled || account.status != "ready" {
                    return Err("mail_account_not_ready");
                }
                let mut op = OperationData {
                    account_id: account_id.clone(),
                    action: action.clone(),
                    state: OperationState::Queued,
                    phase: "initial".into(),
                    actor_id: ctx.actor_id.clone(),
                    frozen_draft: None,
                    base_message: None,
                    remote_draft_id: None,
                    remote_ids: vec![],
                    error: None,
                };
                match action {
                    Action::SaveDraft {
                        draft_id,
                        draft_version,
                    } => {
                        if account.provider != Provider::Graph {
                            return Err("mail_capability_unavailable");
                        }
                        let draft = ctx
                            .objects
                            .get(draft_id)
                            .filter(|s| !s.deleted && s.version == *draft_version)
                            .ok_or("mail_draft_changed")?;
                        let Some(Data::Draft(d)) = &draft.data else {
                            return Err("mail_kind_mismatch");
                        };
                        if d.account_id != *account_id {
                            return Err("mail_account_mismatch");
                        }
                        validate_draft(d, ctx, false)?;
                        op.frozen_draft = Some(d.clone());
                    }
                    Action::Send {
                        draft_id,
                        draft_version,
                        retry_of,
                        duplicate_warning_ack,
                    } => {
                        if ctx.send_claimed {
                            return Err("mail_send_already_queued");
                        }
                        let d = if let Some(previous) = retry_of {
                            let Some(Data::Operation(old)) =
                                ctx.objects.get(previous).and_then(|s| s.data.as_ref())
                            else {
                                return Err("mail_retry_source_required");
                            };
                            if old.state == OperationState::Unknown && !*duplicate_warning_ack {
                                return Err("mail_duplicate_warning_required");
                            }
                            if old.account_id != *account_id
                                || !matches!(
                                    old.state,
                                    OperationState::Unknown | OperationState::Failed
                                )
                                || !matches!(&old.action,Action::Send{draft_id:id,draft_version:v,..} if id==draft_id&&v==draft_version)
                            {
                                return Err("mail_retry_source_required");
                            }
                            old.frozen_draft
                                .as_ref()
                                .ok_or("mail_retry_source_required")?
                        } else {
                            let draft = ctx
                                .objects
                                .get(draft_id)
                                .filter(|s| !s.deleted && s.version == *draft_version)
                                .ok_or("mail_draft_changed")?;
                            let Some(Data::Draft(d)) = &draft.data else {
                                return Err("mail_kind_mismatch");
                            };
                            d
                        };
                        if d.account_id != *account_id {
                            return Err("mail_account_mismatch");
                        }
                        validate_draft(d, ctx, true)?;
                        op.frozen_draft = Some(d.clone());
                    }
                    Action::SetRead {
                        message_id,
                        source_version,
                        is_read,
                    } => {
                        if account.provider == Provider::CloudMail && !*is_read {
                            return Err("mail_capability_unavailable");
                        }
                        op.base_message =
                            Some(message(ctx, message_id, *source_version, account_id)?.clone());
                    }
                    Action::Move {
                        message_id,
                        source_version,
                        folder_id,
                    } => {
                        if account.provider != Provider::Graph {
                            return Err("mail_capability_unavailable");
                        }
                        let Some(Data::Folder(folder)) =
                            ctx.objects.get(folder_id).and_then(|s| s.data.as_ref())
                        else {
                            return Err("mail_folder_not_found");
                        };
                        if folder.account_id != *account_id {
                            return Err("mail_account_mismatch");
                        }
                        if folder.remote_missing {
                            return Err("mail_folder_not_found");
                        }
                        op.base_message =
                            Some(message(ctx, message_id, *source_version, account_id)?.clone());
                    }
                    Action::Delete {
                        message_id,
                        source_version,
                    } => {
                        op.base_message =
                            Some(message(ctx, message_id, *source_version, account_id)?.clone())
                    }
                    Action::Sync {} => {}
                }
                (Kind::Operation, Some(Data::Operation(Box::new(op))))
            }
            Operation::Execute {} => {
                let Some(Data::Operation(d)) = current.and_then(|s| s.data.as_ref()) else {
                    return Err("mail_kind_mismatch");
                };
                if d.state != OperationState::Queued {
                    return Err("mail_operation_not_queued");
                }
                let a = account(ctx, &d.account_id)?;
                if !a.enabled || a.status != "ready" {
                    return Err("mail_account_not_ready");
                }
                let mut d = d.clone();
                d.state = OperationState::InFlight;
                d.phase = "preparing".into();
                (Kind::Operation, Some(Data::Operation(d)))
            }
            Operation::Resolve { resolution } => {
                let Some(Data::Operation(d)) = current.and_then(|s| s.data.as_ref()) else {
                    return Err("mail_kind_mismatch");
                };
                let mut d = d.clone();
                d.state = match resolution.as_str() {
                    "cancel" if d.state == OperationState::Queued => OperationState::Cancelled,
                    "mark_sent"
                        if matches!(
                            d.state,
                            OperationState::Unknown | OperationState::Accepted
                        ) && matches!(d.action, Action::Send { .. }) =>
                    {
                        OperationState::Confirmed
                    }
                    "mark_not_sent" if d.state == OperationState::Unknown => OperationState::Failed,
                    _ => return Err("mail_invalid_resolution"),
                };
                d.phase = "done".into();
                (Kind::Operation, Some(Data::Operation(d)))
            }
        };
        let next = Snapshot {
            id: self.mail_object_id.clone(),
            kind,
            version: self
                .base_version
                .checked_add(1)
                .ok_or("version_exhausted")?,
            deleted: data.is_none(),
            data,
        };
        if !next.valid() {
            return Err("invalid_mail_snapshot");
        }
        Ok(next)
    }
}
fn account<'a>(ctx: &'a Context, id: &str) -> Result<&'a AccountData, &'static str> {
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
fn message<'a>(
    ctx: &'a Context,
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
fn validate_draft(d: &DraftData, ctx: &Context, sending: bool) -> Result<(), &'static str> {
    let a = account(ctx, &d.account_id)?;
    if a.provider == Provider::CloudMail
        && (!d.cc.is_empty() || !d.bcc.is_empty() || d.mode == "reply_all")
    {
        return Err("mail_capability_unavailable");
    }
    if sending && d.to.is_empty() {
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn mail_unknown_retry_preserves_frozen_content_after_local_draft_changes() {
        let account:Snapshot=serde_json::from_value(json!({"id":"account","kind":"account","version":2,"deleted":false,"data":{"provider":"graph","config_id":"graph","label":"Synthetic","enabled":true,"remote_id":"remote-account","address":"owner@example.test","status":"ready","error":null,"last_sync_at":null}})).unwrap();
        let draft:DraftData=serde_json::from_value(json!({"account_id":"account","mode":"new","source_message_id":null,"to":[{"name":"Test","address":"test@example.test"}],"cc":[],"bcc":[],"subject":"Original frozen content","body_text":"Original body","attachments":[],"tags":[],"links":[]})).unwrap();
        let previous = Snapshot {
            id: "old-attempt".into(),
            kind: Kind::Operation,
            version: 3,
            deleted: false,
            data: Some(Data::Operation(Box::new(OperationData {
                account_id: "account".into(),
                action: Action::Send {
                    draft_id: "draft".into(),
                    draft_version: 1,
                    retry_of: None,
                    duplicate_warning_ack: false,
                },
                state: OperationState::Unknown,
                phase: "dispatch".into(),
                actor_id: "client".into(),
                frozen_draft: Some(draft.clone()),
                base_message: None,
                remote_draft_id: Some("old-remote-draft".into()),
                remote_ids: vec![],
                error: Some("mail_remote_response_lost".into()),
            }))),
        };
        let mut edited = draft.clone();
        edited.subject = "Later local edits".into();
        let current = Snapshot {
            id: "draft".into(),
            kind: Kind::Draft,
            version: 2,
            deleted: false,
            data: Some(Data::Draft(edited)),
        };
        let ctx = Context {
            objects: [account, previous.clone(), current]
                .into_iter()
                .map(|s| (s.id.clone(), s))
                .collect(),
            actor_id: "client".into(),
            ..Context::default()
        };
        let mut request = Mutation {
            request_id: "retry-request".into(),
            mail_object_id: "new-attempt".into(),
            base_version: 0,
            operation: Operation::Queue {
                account_id: "account".into(),
                action: Action::Send {
                    draft_id: "draft".into(),
                    draft_version: 1,
                    retry_of: Some("old-attempt".into()),
                    duplicate_warning_ack: false,
                },
            },
        };
        request.normalize().unwrap();
        assert_eq!(
            request.apply(None, &ctx),
            Err("mail_duplicate_warning_required")
        );
        let Operation::Queue {
            action:
                Action::Send {
                    duplicate_warning_ack,
                    ..
                },
            ..
        } = &mut request.operation
        else {
            unreachable!()
        };
        *duplicate_warning_ack = true;
        let next = request.apply(None, &ctx).unwrap();
        let Some(Data::Operation(op)) = next.data else {
            unreachable!()
        };
        assert_eq!(op.frozen_draft, Some(draft));
        assert_eq!(op.state, OperationState::Queued);
        assert!(op.remote_draft_id.is_none());
        let execute = Mutation {
            request_id: "no-replay".into(),
            mail_object_id: previous.id.clone(),
            base_version: previous.version,
            operation: Operation::Execute {},
        };
        assert_eq!(
            execute.apply(Some(&previous), &ctx),
            Err("mail_operation_not_queued")
        );
    }
}
