use super::{
    RuleVersion,
    context::{account, message, validate_draft},
    line,
};
use crate::{core::identity::valid_id, modules::mail::model::*};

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
            Operation::DeleteDraft {} | Operation::Execute {} | Operation::DisconnectAccount {} => {
                true
            }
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
        self.apply_with_rules(current, &ctx.view(), RuleVersion::CURRENT)
    }

    pub(crate) fn apply_with_rules(
        &self,
        current: Option<&Snapshot>,
        ctx: &ContextView<'_>,
        rules: RuleVersion,
    ) -> Result<Snapshot, &'static str> {
        if rules != RuleVersion::MultiProvider
            && matches!(
                self.operation,
                Operation::DisconnectAccount {}
                    | Operation::CreateAccount {
                        provider: Provider::Gmail | Provider::Hosted,
                        ..
                    }
            )
        {
            return Err("mail_capability_unavailable");
        }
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
            Operation::DisconnectAccount {} => {
                let Some(Data::Account(d)) = current.and_then(|s| s.data.as_ref()) else {
                    return Err("mail_kind_mismatch");
                };
                let mut d = d.clone();
                d.status = "disconnected".into();
                d.error = None;
                (Kind::Account, Some(Data::Account(d)))
            }
            Operation::CreateDraft { data } | Operation::ReplaceDraft { data } => {
                if current.is_some_and(|s| s.kind != Kind::Draft) {
                    return Err("mail_kind_mismatch");
                }
                if current.is_some_and(|s| s.account_id() != Some(data.account_id.as_str())) {
                    return Err("mail_account_mismatch");
                }
                validate_draft(data, ctx, false, rules)?;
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
                    actor_id: ctx.actor_id.to_owned(),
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
                        if account.provider != Provider::Graph
                            && !(rules == RuleVersion::MultiProvider
                                && account.provider == Provider::Gmail)
                        {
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
                        validate_draft(d, ctx, false, rules)?;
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
                        validate_draft(d, ctx, true, rules)?;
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
                        if account.provider != Provider::Graph
                            && !(rules == RuleVersion::MultiProvider
                                && matches!(account.provider, Provider::Gmail | Provider::Hosted))
                        {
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
