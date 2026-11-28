use super::{
    AccountData, Action, Context, ContextView, Data, Kind, Mutation, Operation, OperationData,
    OperationState, Provider, RuleVersion, Snapshot,
    rules::{account, line, message, validate_draft},
    storage,
};
use crate::core::{
    http::{ApiError, Reply},
    identity::{Device, Scope, valid_id},
};
use rusqlite::{OptionalExtension, Transaction};
use serde_json::json;

pub(crate) fn mutate(
    tx: &Transaction<'_>,
    device: Device,
    mut request: Mutation,
) -> Result<Reply, ApiError> {
    device.sync_scope.check(Scope::Mail)?;
    if device.baseline_required {
        return Err(ApiError::conflict("baseline_required"));
    }
    request.normalize().map_err(ApiError::bad_request)?;
    let canonical = serde_json::to_string(&request).map_err(|_| ApiError::internal())?;
    let prior = tx
        .query_row(
            "SELECT request_json,response_status,response_json FROM mail_requests WHERE device_id=?1 AND request_id=?2",
            (&device.device_id, &request.request_id),
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, u16>(1)?, r.get::<_, String>(2)?)),
        )
        .optional()?;
    if let Some((old, status, body)) = prior {
        if old != canonical {
            return Err(ApiError::conflict("idempotency_key_reused"));
        }
        return Reply::from_cached(status, &body);
    }
    if let Operation::CreateAccount { provider, .. } = &request.operation {
        let config = super::config::Config::load().map_err(super::oauth::provider_error)?;
        match provider {
            Provider::Graph => {
                super::providers::graph::Graph::new(&config)
                    .map_err(super::oauth::provider_error)?;
            }
            Provider::Gmail => {
                super::providers::gmail::Gmail::new(&config)
                    .map_err(super::oauth::provider_error)?;
            }
            Provider::Hosted => {
                if config.hosted.is_none() {
                    return Err(ApiError::bad_request("mail_hosted_not_configured"));
                }
            }
            Provider::CloudMail => return Err(ApiError::bad_request("mail_provider_unavailable")),
        }
    }
    if matches!(
        request.operation,
        Operation::CreateDraft { .. } | Operation::ReplaceDraft { .. } | Operation::DeleteDraft {}
    ) {
        return Err(ApiError::bad_request("mail_source_read_only"));
    }
    if matches!(&request.operation, Operation::Resolve { resolution } if resolution != "cancel") {
        return Err(ApiError::bad_request("mail_source_read_only"));
    }
    if let Operation::Queue { account_id, action } = &request.operation {
        if !matches!(action, Action::Sync {}) {
            return Err(ApiError::bad_request("mail_source_read_only"));
        }
        if storage::load(tx, account_id)?.is_some_and(|account| {
            matches!(account.data, Some(Data::Account(data)) if data.provider == Provider::CloudMail)
        }) {
            return Err(ApiError::bad_request("mail_provider_unavailable"));
        }
    }
    let current = storage::load(tx, &request.mail_object_id)?;
    let reference = storage::high(tx)?;
    let ctx = storage::context(tx, &request, current.as_ref(), &device.device_id)?;
    let reply = match request.apply(current.as_ref(), &ctx) {
        Ok(next) => {
            if matches!(request.operation, Operation::DisconnectAccount {}) {
                let busy: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM mail_objects WHERE kind='operation' AND json_extract(data,'$.account_id')=?1 AND json_extract(data,'$.state')='in_flight')",
                    [&next.id],
                    |r| r.get(0),
                )?;
                if busy {
                    return Err(ApiError::conflict("mail_account_busy"));
                }
                tx.execute(
                    "DELETE FROM mail_credentials WHERE account_id=?1",
                    [&next.id],
                )?;
                tx.execute(
                    "DELETE FROM mail_authorizations WHERE account_id=?1",
                    [&next.id],
                )?;
            }
            let sequence = storage::store(tx, &device.device_id, &next)?;
            Reply::ok(json!({"mail":next,"sequence":sequence}))
        }
        Err("mail_attachment_unavailable") => {
            return Err(ApiError::bad_request("mail_attachment_unavailable"));
        }
        Err("version_exhausted") => return Err(ApiError::conflict("version_exhausted")),
        Err(code) => Reply::conflict(json!({"error":code,"current":current})),
    };
    if !matches!(
        request.operation,
        Operation::Queue { .. } | Operation::Execute {} | Operation::Resolve { .. }
    ) {
        crate::core::sync::conflicts::capture(
            tx,
            &device.device_id,
            &super::SYNC_ENTITY,
            &canonical,
            &reply,
        )?;
    }
    tx.execute(
        "INSERT INTO mail_requests(device_id,request_id,request_json,response_status,response_json,reference_sequence,rule_version) VALUES(?1,?2,?3,?4,?5,?6,?7)",
        (
            &device.device_id,
            &request.request_id,
            canonical,
            reply.status.as_u16(),
            reply.body.to_string(),
            reference,
            RuleVersion::CURRENT as i64,
        ),
    )?;
    Ok(reply)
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

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::RuleVersion;
    use serde_json::json;

    #[test]
    fn mail_recipient_rules_preserve_legacy_to_requirement_and_cloud_capabilities() {
        let account: Snapshot = serde_json::from_value(json!({"id":"account","kind":"account","version":2,"deleted":false,
            "data":{"provider":"graph","config_id":"graph","label":"test","enabled":true,"remote_id":"remote",
            "address":"owner@example.test","status":"ready","error":null,"last_sync_at":null}})).unwrap();
        let mut draft: DraftData = serde_json::from_value(json!({"account_id":"account","mode":"new","source_message_id":null,
            "to":[],"cc":[],"bcc":[],"subject":"Recipients","body_text":"test","attachments":[],"tags":[],"links":[]})).unwrap();
        let request = Mutation {
            request_id: "send".into(),
            mail_object_id: "attempt".into(),
            base_version: 0,
            operation: Operation::Queue {
                account_id: "account".into(),
                action: Action::Send {
                    draft_id: "draft".into(),
                    draft_version: 1,
                    retry_of: None,
                    duplicate_warning_ack: false,
                },
            },
        };
        let recipient = Address {
            name: "Test".into(),
            address: "recipient@example.test".into(),
        };
        for field in ["cc", "bcc", "none"] {
            draft.cc = if field == "cc" {
                vec![recipient.clone()]
            } else {
                vec![]
            };
            draft.bcc = if field == "bcc" {
                vec![recipient.clone()]
            } else {
                vec![]
            };
            let mut ctx = Context {
                objects: [
                    account.clone(),
                    Snapshot {
                        id: "draft".into(),
                        kind: Kind::Draft,
                        version: 1,
                        deleted: false,
                        data: Some(Data::Draft(draft.clone())),
                    },
                ]
                .into_iter()
                .map(|s| (s.id.clone(), s))
                .collect(),
                actor_id: "client".into(),
                ..Context::default()
            };
            assert_eq!(
                request.apply_with_rules(None, &ctx.view(), RuleVersion::ToRequired),
                Err("mail_recipient_required")
            );
            let current = request.apply(None, &ctx);
            if field == "none" {
                assert_eq!(current, Err("mail_recipient_required"));
            } else {
                let Some(Data::Operation(op)) = current.unwrap().data else {
                    panic!("operation")
                };
                assert_eq!(op.frozen_draft, Some(draft.clone()));
            }
            let Some(Data::Account(a)) = &mut ctx.objects.get_mut("account").unwrap().data else {
                panic!("account")
            };
            a.provider = Provider::CloudMail;
            a.config_id = "https://cloud.example.test/".into();
            for rules in [RuleVersion::ToRequired, RuleVersion::AnyRecipient] {
                assert_eq!(
                    request.apply_with_rules(None, &ctx.view(), rules),
                    Err(if field == "none" {
                        "mail_recipient_required"
                    } else {
                        "mail_capability_unavailable"
                    })
                );
            }
        }
        assert_eq!(RuleVersion::try_from(3), Ok(RuleVersion::MultiProvider));
        assert_eq!(RuleVersion::try_from(4), Err("invalid_mail_rule_version"));
    }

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
