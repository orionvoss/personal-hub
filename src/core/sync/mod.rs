//! Shared protocol, legacy writes and delivery of the unified history.
mod changes;
pub(crate) mod http;

#[cfg(test)]
pub(crate) use changes::module_select_sql;
pub(crate) use changes::{MODULE_PROTOCOL, high_watermark};

use crate::core::{
    http::{ApiError, Reply},
    identity::{Device, Scope, valid_id},
};
use rusqlite::{OptionalExtension, Row, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub(crate) struct EntityAdapter {
    pub(crate) entity_type: &'static str,
    pub(crate) scope: Scope,
    pub(crate) request_table: &'static str,
    /// Sync-history columns contributed by this entity.
    pub(crate) sync_columns: &'static [&'static str],
    pub(crate) decode_sync_row: fn(&Row<'_>) -> rusqlite::Result<Value>,
    pub(crate) receipt_sequence_sql: Option<fn(i32) -> &'static [&'static str]>,
}

pub(crate) fn find_entity(
    entities: &'static [&'static EntityAdapter],
    kind: &str,
) -> Option<&'static EntityAdapter> {
    entities.iter().copied().find(|e| e.entity_type == kind)
}

fn decode_record_sync_row(row: &Row<'_>) -> rusqlite::Result<Value> {
    Ok(json!(Record {
        id: row.get("record_id")?,
        version: row.get("version")?,
        deleted: row.get("deleted")?,
        content: row.get("content")?,
    }))
}

pub(crate) const RECORD_ENTITY: EntityAdapter = EntityAdapter {
    entity_type: "record",
    scope: Scope::All,
    request_table: "sync_requests",
    sync_columns: &["record_id", "content"],
    decode_sync_row: decode_record_sync_row,
    receipt_sequence_sql: None,
};

const PROTOCOL_HEADER: &str = "x-personal-hub-sync-protocol";
pub(crate) const PROTOCOL: u8 = 16;
const GENERATION_HEADER: &str = "x-personal-hub-generation";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Push {
    pub(crate) request_id: String,
    pub(crate) record_id: String,
    pub(crate) base_version: i64,
    pub(crate) operation: Operation,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Operation {
    Put { content: String },
    Delete {},
}

#[derive(Serialize)]
struct Record {
    id: String,
    version: i64,
    deleted: bool,
    content: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pull {
    #[serde(default)]
    after: i64,
    #[serde(default = "default_limit")]
    limit: usize,
}

fn default_limit() -> usize {
    100
}

pub(crate) fn valid_generation(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

// This runs after authentication and before body/cursor parsing or cache lookup.
pub(crate) fn check_generation(
    headers: &axum::http::HeaderMap,
    device: &Device,
) -> Result<(), ApiError> {
    let mut values = headers.get_all(GENERATION_HEADER).iter();
    let value = values
        .next()
        .ok_or_else(|| ApiError::bad_request("sync_generation_required"))?;
    let value = value
        .to_str()
        .map_err(|_| ApiError::bad_request("invalid_sync_generation"))?;
    if values.next().is_some() || !valid_generation(value) {
        return Err(ApiError::bad_request("invalid_sync_generation"));
    }
    if value != device.sync_generation {
        return Err(ApiError::conflict("sync_generation_mismatch"));
    }
    let mut protocol = headers.get_all(PROTOCOL_HEADER).iter();
    if protocol.next().and_then(|value| value.to_str().ok()) != Some(PROTOCOL.to_string().as_str())
        || protocol.next().is_some()
    {
        return Err(ApiError::conflict("sync_protocol_upgrade_required"));
    }
    Ok(())
}

fn push(transaction: &Transaction<'_>, device: Device, request: Push) -> Result<Reply, ApiError> {
    if !device.sync_scope.is_all() {
        return Err(ApiError::conflict("module_sync_required"));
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
    transaction.execute(
        "INSERT INTO sync_requests (device_id, request_id, request_json, response_status, response_json)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        (&device.device_id, &request.request_id, request_json, reply.status.as_u16(), reply.body.to_string()),
    )?;
    Ok(reply)
}
