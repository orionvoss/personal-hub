use super::{HEADER_ID, Mutation, storage, validate_context};
use crate::core::{
    http::{ApiError, Reply},
    identity::Device,
};
use rusqlite::{OptionalExtension, Transaction};
use serde_json::json;

pub(super) fn mutate(
    tx: &Transaction<'_>,
    device: Device,
    mut request: Mutation,
) -> Result<Reply, ApiError> {
    device.sync_scope.check_entity("vault")?;
    if device.baseline_required {
        return Err(ApiError::conflict("baseline_required"));
    }
    request.normalize().map_err(ApiError::bad_request)?;
    let canonical = serde_json::to_string(&request).map_err(|_| ApiError::internal())?;
    let prior=tx.query_row("SELECT request_json,response_status,response_json FROM vault_requests WHERE device_id=?1 AND request_id=?2",(&device.device_id,&request.request_id),|r|Ok((r.get::<_,String>(0)?,r.get::<_,u16>(1)?,r.get::<_,String>(2)?))).optional()?;
    if let Some((original, status, body)) = prior {
        if original != canonical {
            return Err(ApiError::conflict("idempotency_key_reused"));
        }
        return Reply::from_cached(status, &body);
    }
    let current = storage::load(tx, &request.vault_object_id)?;
    let header = storage::load(tx, HEADER_ID)?;
    let active: i64 = tx.query_row(
        "SELECT count(*) FROM vault_objects WHERE kind='item' AND deleted=0",
        [],
        |r| r.get(0),
    )?;
    let reference = storage::sequence(tx)?;
    let candidate = request.apply(current.as_ref()).and_then(|candidate| {
        validate_context(&candidate, header.as_ref(), active, current.as_ref())?;
        Ok(candidate)
    });
    let reply = match candidate {
        Ok(next) => {
            let sequence = storage::store(tx, &device.device_id, &next)?;
            Reply::ok(json!({"vault":next,"sequence":sequence}))
        }
        Err("version_exhausted") => return Err(ApiError::conflict("version_exhausted")),
        Err(code) => Reply::conflict(json!({"error":code,"current":current})),
    };
    crate::core::sync::conflicts::capture(tx, &device.device_id, "vault", &canonical, &reply)?;
    tx.execute("INSERT INTO vault_requests(device_id,request_id,request_json,response_status,response_json,reference_sequence) VALUES(?1,?2,?3,?4,?5,?6)",(&device.device_id,&request.request_id,canonical,reply.status.as_u16(),reply.body.to_string(),reference))?;
    Ok(reply)
}
