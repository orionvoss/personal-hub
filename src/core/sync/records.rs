use super::model::{Operation, Push, Record};
use crate::core::{
    http::{ApiError, Reply},
    identity::{Device, valid_id},
};
use rusqlite::{OptionalExtension, Transaction};
use serde_json::json;

pub(super) fn push(
    transaction: &Transaction<'_>,
    device: Device,
    request: Push,
) -> Result<Reply, ApiError> {
    if !device.sync_scope.is_all() {
        return Err(ApiError::conflict("module_sync_required"));
    }
    if device.baseline_required {
        return Err(ApiError::conflict("baseline_required"));
    }
    if !valid_id(&request.request_id)
        || !valid_id(&request.record_id)
        || request.base_version < 0
        || matches!(&request.operation, Operation::Put { content } if content.len() > 8192)
    {
        return Err(ApiError::bad_request("invalid_mutation"));
    }
    // Typed serialization fixes field order and ignores JSON whitespace/property order.
    // Unknown fields are rejected, so no meaningful field is silently omitted.
    let request_json = serde_json::to_string(&request).map_err(|_| ApiError::internal())?;
    let cached = transaction.query_row(
        "SELECT request_json, response_status, response_json FROM sync_requests WHERE device_id=?1 AND request_id=?2",
        (&device.device_id, &request.request_id),
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, u16>(1)?, row.get::<_, String>(2)?)),
    ).optional()?;
    if let Some((prior, status, body)) = cached {
        if prior != request_json {
            return Err(ApiError::conflict("idempotency_key_reused"));
        }
        return Reply::from_cached(status, &body);
    }

    let current = transaction
        .query_row(
            "SELECT id, version, deleted, content FROM sync_records WHERE id=?1",
            [&request.record_id],
            |row| {
                Ok(Record {
                    id: row.get(0)?,
                    version: row.get(1)?,
                    deleted: row.get(2)?,
                    content: row.get(3)?,
                })
            },
        )
        .optional()?;
    let reply = if current.as_ref().is_some_and(|record| record.deleted) {
        Reply::conflict(json!({"error": "record_deleted", "current": current}))
    } else if current.as_ref().map_or(0, |record| record.version) != request.base_version
        || (current.is_none() && matches!(&request.operation, Operation::Delete { .. }))
    {
        Reply::conflict(json!({"error": "version_conflict", "current": current}))
    } else {
        let version = request
            .base_version
            .checked_add(1)
            .ok_or_else(|| ApiError::conflict("version_exhausted"))?;
        let (deleted, content) = match request.operation {
            Operation::Put { content } => (false, Some(content)),
            Operation::Delete { .. } => (true, None),
        };
        transaction.execute(
            "INSERT INTO sync_records (id, version, deleted, content) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET version=excluded.version, deleted=excluded.deleted, content=excluded.content",
            (&request.record_id, version, deleted, &content),
        )?;
        transaction.execute(
            "INSERT INTO sync_changes (record_id, version, deleted, content, device_id) VALUES (?1, ?2, ?3, ?4, ?5)",
            (&request.record_id, version, deleted, &content, &device.device_id),
        )?;
        let sequence = transaction.last_insert_rowid();
        Reply::ok(json!({
            "record": Record { id: request.record_id, version, deleted, content },
            "sequence": sequence
        }))
    };
    // Cache successful mutations AND version/deletion conflicts. An internal SQL failure
    // is not cached: all preceding record/change/cache writes roll back together.
    super::conflicts::capture(
        transaction,
        &device.device_id,
        "record",
        &request_json,
        &reply,
    )?;
    transaction.execute(
        "INSERT INTO sync_requests (device_id, request_id, request_json, response_status, response_json)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        (&device.device_id, &request.request_id, request_json, reply.status.as_u16(), reply.body.to_string()),
    )?;
    Ok(reply)
}
