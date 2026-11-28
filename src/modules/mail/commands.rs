use super::{
    AccountData, Data, Kind, Mutation, Operation, Provider, Snapshot, rules::line, storage,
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
        }
    }
    let current = storage::load(tx, &request.mail_object_id)?;
    let reference = storage::high(tx)?;
    let reply = match request.apply(current.as_ref()) {
        Ok(next) => {
            if matches!(request.operation, Operation::DisconnectAccount {}) {
                let busy: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM mail_sync_runs WHERE account_id=?1 AND state='running')",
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
        Err("version_exhausted") => return Err(ApiError::conflict("version_exhausted")),
        Err(code) => Reply::conflict(json!({"error":code,"current":current})),
    };
    crate::core::sync::conflicts::capture(
        tx,
        &device.device_id,
        &super::SYNC_ENTITY,
        &canonical,
        &reply,
    )?;
    tx.execute(
        "INSERT INTO mail_requests(device_id,request_id,request_json,response_status,response_json,reference_sequence) VALUES(?1,?2,?3,?4,?5,?6)",
        (
            &device.device_id,
            &request.request_id,
            canonical,
            reply.status.as_u16(),
            reply.body.to_string(),
            reference,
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
            Operation::Annotate { local } => local.valid(),
            Operation::DisconnectAccount {} | Operation::SetLocalRead { .. } => true,
        };
        if good {
            Ok(())
        } else {
            Err("invalid_mail_mutation")
        }
    }

    pub(crate) fn apply(&self, current: Option<&Snapshot>) -> Result<Snapshot, &'static str> {
        if current.map_or(0, |s| s.version) != self.base_version {
            return Err("version_conflict");
        }
        if current.is_some_and(|s| s.deleted) {
            return Err("mail_object_deleted");
        }
        let (kind, data) = match &self.operation {
            Operation::CreateAccount {
                provider,
                config_id,
                label,
            } if current.is_none() => (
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
            Operation::Annotate { local } => {
                let Some(Data::Message(d)) = current.and_then(|s| s.data.as_ref()) else {
                    return Err("mail_kind_mismatch");
                };
                let mut d = d.clone();
                d.local = local.clone();
                (Kind::Message, Some(Data::Message(d)))
            }
            Operation::SetLocalRead { read } => {
                let Some(Data::Message(d)) = current.and_then(|s| s.data.as_ref()) else {
                    return Err("mail_kind_mismatch");
                };
                let mut d = d.clone();
                d.local.read = *read;
                (Kind::Message, Some(Data::Message(d)))
            }
            Operation::CreateAccount { .. } => return Err("version_conflict"),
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
