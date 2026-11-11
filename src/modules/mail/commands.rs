use super::{RuleVersion, model::*, storage};
use crate::core::{
    http::{ApiError, Reply},
    identity::Device,
};
use rusqlite::{OptionalExtension, Transaction};
use serde_json::json;
pub(crate) fn mutate(
    tx: &Transaction<'_>,
    device: Device,
    mut request: Mutation,
) -> Result<Reply, ApiError> {
    device.sync_scope.check_entity("mail")?;
    if device.baseline_required {
        return Err(ApiError::conflict("baseline_required"));
    }
    request.normalize().map_err(ApiError::bad_request)?;
    let canonical = serde_json::to_string(&request).map_err(|_| ApiError::internal())?;
    let prior=tx.query_row("SELECT request_json,response_status,response_json FROM mail_requests WHERE device_id=?1 AND request_id=?2",(&device.device_id,&request.request_id),|r|Ok((r.get::<_,String>(0)?,r.get::<_,u16>(1)?,r.get::<_,String>(2)?))).optional()?;
    if let Some((old, status, body)) = prior {
        if old != canonical {
            return Err(ApiError::conflict("idempotency_key_reused"));
        }
        return Reply::from_cached(status, &body);
    }
    if let Operation::CreateAccount {
        provider,
        config_id,
        ..
    } = &request.operation
    {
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
            Provider::CloudMail => {
                super::providers::cloud::Cloud::new(&config, config_id)
                    .map_err(super::oauth::provider_error)?;
            }
        }
    }
    let current = storage::load(tx, &request.mail_object_id)?;
    let reference = storage::high(tx)?;
    let ctx = storage::context(tx, &request, current.as_ref(), &device.device_id)?;
    let reply = match request.apply(current.as_ref(), &ctx) {
        Ok(next) => {
            if matches!(request.operation, Operation::DisconnectAccount {}) {
                let busy: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM mail_objects WHERE kind='operation' AND json_extract(data,'$.account_id')=?1 AND json_extract(data,'$.state')='in_flight')", [&next.id], |r| r.get(0))?;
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
            if let Some(Data::Operation(op)) = &next.data
                && let Action::Send {
                    draft_id,
                    draft_version,
                    retry_of,
                    ..
                } = &op.action
                && matches!(request.operation, Operation::Queue { .. })
            {
                tx.execute("INSERT INTO mail_send_claims(draft_id,draft_version,attempt_key,operation_id) VALUES(?1,?2,?3,?4)",(draft_id,draft_version,retry_of.as_deref().unwrap_or("initial"),&next.id))?;
            }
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
        crate::core::sync::conflicts::capture(tx, &device.device_id, "mail", &canonical, &reply)?;
    }
    tx.execute("INSERT INTO mail_requests(device_id,request_id,request_json,response_status,response_json,reference_sequence,rule_version) VALUES(?1,?2,?3,?4,?5,?6,?7)",(&device.device_id,&request.request_id,canonical,reply.status.as_u16(),reply.body.to_string(),reference,RuleVersion::CURRENT as i64))?;
    Ok(reply)
}
