use super::{
    AccountData, Data, Kind, Mutation, Operation, Provider, Snapshot, rules::line, storage,
};
use crate::core::{
    http::{ApiError, Reply},
    identity::{OwnerContext, valid_id},
};
use rusqlite::{OptionalExtension, Transaction};
use serde_json::json;

pub(crate) fn mutate(
    tx: &Transaction<'_>,
    device: OwnerContext,
    mut request: Mutation,
) -> Result<Reply, ApiError> {
    request.normalize().map_err(ApiError::bad_request)?;
    let canonical = serde_json::to_string(&request).map_err(|_| ApiError::internal())?;
    if let Some(reply) = previous(
        tx,
        &device.receipt_namespace,
        &request.request_id,
        &canonical,
    )? {
        return Ok(reply);
    }
    dispatch(tx, device, request, canonical)
}

pub(super) fn previous(
    tx: &Transaction<'_>,
    actor: &str,
    key: &str,
    canonical: &str,
) -> Result<Option<Reply>, ApiError> {
    crate::core::sync::check_receipt(tx, "mail", actor, key)?;
    let prior = tx
        .query_row(
            "SELECT request_json,response_status,response_json,json_type(request_json,'$.redacted') IS NOT NULL FROM mail_requests WHERE receipt_namespace=?1 AND request_id=?2",
            (actor,key),
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, u16>(1)?, r.get::<_, String>(2)?, r.get::<_,bool>(3)?)),
        )
        .optional()?;
    if let Some((old, status, body, redacted)) = prior {
        if redacted {
            return Err(ApiError::conflict("receipt_expired"));
        }
        if !crate::core::storage::same_json(&old, canonical) {
            return Err(ApiError::conflict("idempotency_key_reused"));
        }
        return Reply::from_cached(status, &body).map(Some);
    }
    Ok(None)
}

fn dispatch(
    tx: &Transaction<'_>,
    device: OwnerContext,
    request: Mutation,
    canonical: String,
) -> Result<Reply, ApiError> {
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
            Provider::Hosted | Provider::Cloudflare => {
                return Err(ApiError::bad_request("mail_provider_mismatch"));
            }
        }
    }
    if let Operation::CreateMailbox { address, .. } = &request.operation {
        let config = super::config::Config::load().map_err(super::oauth::provider_error)?;
        if !config.inbound.is_some_and(|c| c.allows(address)) {
            return Err(ApiError::bad_request("mail_domain_unavailable"));
        }
        if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM mail_inbound_routes WHERE address=?1)",
            [address],
            |r| r.get::<_, bool>(0),
        )? {
            return Err(ApiError::conflict("mail_address_in_use"));
        }
    }
    let current = storage::load(tx, &request.mail_object_id)?;
    // Keep the legacy disconnect transition replayable for old backups only.
    if matches!(request.operation, Operation::DisconnectAccount {})
        && matches!(current.as_ref().and_then(|s|s.data.as_ref()), Some(Data::Account(a)) if matches!(a.provider, Provider::Cloudflare | Provider::Hosted))
    {
        return Err(ApiError::bad_request("mail_provider_mismatch"));
    }
    if current.as_ref().is_some_and(|s| s.deleted || s.trashed()) {
        return Err(ApiError::conflict("mail_object_deleted"));
    }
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
            let sequence = storage::store_metadata(tx, &device.receipt_namespace, &next)?;
            if let Some(Data::Account(a)) = &next.data
                && a.provider == Provider::Cloudflare
            {
                // Changing a label must not move the acceptance boundary.
                tx.execute("INSERT INTO mail_inbound_routes(account_id,address,enabled_since_ms)
                        VALUES(?1,?2,CASE WHEN ?3 THEN CAST(unixepoch('subsec')*1000 AS INTEGER) END)
                        ON CONFLICT(account_id) DO UPDATE SET enabled_since_ms=CASE WHEN ?3
                        THEN coalesce(enabled_since_ms,excluded.enabled_since_ms) END",
                        (&next.id,&a.address,a.enabled))?;
            }
            Reply::ok(json!({"mail":next,"sequence":sequence}))
        }
        Err("version_exhausted") => return Err(ApiError::conflict("version_exhausted")),
        Err(code) => Reply::conflict(json!({"error":code,"current":current})),
    };
    record(
        tx,
        &device.receipt_namespace,
        &request.request_id,
        canonical,
        reference,
        reply,
    )
}

pub(super) fn record(
    tx: &Transaction<'_>,
    actor: &str,
    key: &str,
    canonical: String,
    reference: i64,
    reply: Reply,
) -> Result<Reply, ApiError> {
    tx.execute(
        "INSERT INTO mail_requests(receipt_namespace,request_id,request_json,response_status,response_json,reference_sequence) VALUES(?1,?2,?3,?4,?5,?6)",
        (
            actor,
            key,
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
        let good = match &mut self.operation {
            Operation::CreateMailbox { address, label } => {
                address.make_ascii_lowercase();
                self.base_version == 0
                    && super::rules::valid_address(address)
                    && !label.trim().is_empty()
                    && line(label, 256)
            }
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
            Operation::CreateMailbox { address, label } if current.is_none() => (
                Kind::Account,
                Some(Data::Account(AccountData {
                    provider: Provider::Cloudflare,
                    config_id: "cloudflare".into(),
                    label: label.clone(),
                    enabled: true,
                    remote_id: Some(address.clone()),
                    address: Some(address.clone()),
                    status: "ready".into(),
                    error: None,
                    last_sync_at: None,
                })),
            ),
            Operation::UpdateAccount { label, enabled } => {
                let Some(Data::Account(d)) = current.and_then(|s| s.data.as_ref()) else {
                    return Err("mail_kind_mismatch");
                };
                let mut d = d.clone();
                if d.provider == Provider::Cloudflare && d.status == "disconnected" {
                    return Err("mail_object_deleted");
                }
                d.label = label.clone();
                d.enabled = *enabled;
                (Kind::Account, Some(Data::Account(d)))
            }
            Operation::DisconnectAccount {} => {
                let Some(Data::Account(d)) = current.and_then(|s| s.data.as_ref()) else {
                    return Err("mail_kind_mismatch");
                };
                let mut d = d.clone();
                if d.provider == Provider::Cloudflare {
                    d.enabled = false;
                }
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
            Operation::CreateMailbox { .. } | Operation::CreateAccount { .. } => {
                return Err("version_conflict");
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
