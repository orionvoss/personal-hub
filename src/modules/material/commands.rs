use super::{Mutation, storage};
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
    device.sync_scope.check_entity("material")?;
    if device.baseline_required {
        return Err(ApiError::conflict("baseline_required"));
    }
    request.normalize().map_err(ApiError::bad_request)?;
    let canonical = serde_json::to_string(&request).map_err(|_| ApiError::internal())?;
    let cached=tx.query_row("SELECT request_json,response_status,response_json FROM material_requests WHERE device_id=?1 AND request_id=?2",(&device.device_id,&request.request_id),|r|Ok((r.get::<_,String>(0)?,r.get::<_,u16>(1)?,r.get::<_,String>(2)?))).optional()?;
    if let Some((old, status, body)) = cached {
        if old != canonical {
            return Err(ApiError::conflict("idempotency_key_reused"));
        }
        return Reply::from_cached(status, &body);
    }
    let current = storage::load(tx, &request.material_id)?;
    let blobs = storage::blobs_for(tx, &request)?;
    let reference = storage::sequence(tx)?;
    let reply = match request.apply(current.as_ref(), &blobs) {
        Ok(next) => {
            let sequence = storage::store(tx, &device.device_id, &next)?;
            Reply::ok(json!({"material":next,"sequence":sequence}))
        }
        Err("material_blob_unavailable") => {
            return Err(ApiError::bad_request("material_blob_unavailable"));
        }
        Err("version_exhausted") => return Err(ApiError::conflict("version_exhausted")),
        Err(code) => Reply::conflict(json!({"error":code,"current":current})),
    };
    crate::core::sync::conflicts::capture(tx, &device.device_id, "material", &canonical, &reply)?;
    tx.execute("INSERT INTO material_requests(device_id,request_id,request_json,response_status,response_json,reference_sequence) VALUES(?1,?2,?3,?4,?5,?6)",(&device.device_id,&request.request_id,canonical,reply.status.as_u16(),reply.body.to_string(),reference))?;
    Ok(reply)
}
