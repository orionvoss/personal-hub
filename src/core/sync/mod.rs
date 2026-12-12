//! Shared protocol, legacy writes and delivery of the unified history.
mod changes;
pub(crate) mod conflicts;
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

pub(crate) type ConflictCheckFn =
    fn(&conflicts::Conflict, &conflicts::Decision, &Value) -> Result<(), ApiError>;
pub(crate) type ConflictEnrichFn =
    fn(&rusqlite::Connection, &conflicts::Conflict, &mut Value) -> Result<(), ApiError>;

pub(crate) struct EntityAdapter {
    pub(crate) entity_type: &'static str,
    pub(crate) scope: Scope,
    pub(crate) min_schema: i32,
    pub(crate) sync_id_column: &'static str,
    pub(crate) command_id_field: &'static str,
    pub(crate) request_table: &'static str,
    /// `(min_schema, sync_changes_column_name)`
    pub(crate) sync_columns: &'static [(i32, &'static str)],
    pub(crate) decode_sync_row: fn(&Row<'_>) -> rusqlite::Result<Value>,
    pub(crate) sync_canonical: fn(Value) -> Result<String, ApiError>,
    pub(crate) sync_command: fn(&Transaction<'_>, Device, Value) -> Result<Reply, ApiError>,
    pub(crate) local_candidate: fn(&Value, &Value) -> Value,
    pub(crate) validate_decision: Option<ConflictCheckFn>,
    pub(crate) validate_current: Option<ConflictCheckFn>,
    pub(crate) recheck_decision_on_apply: bool,
    pub(crate) check_backup_decision_current: Option<fn(&conflicts::Conflict) -> bool>,
    pub(crate) dedicated_channel_reject: Option<&'static str>,
    pub(crate) redact_conflict_detail: Option<fn(&conflicts::Conflict, &mut Value)>,
    pub(crate) enrich_conflict_detail: Option<ConflictEnrichFn>,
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

fn record_sync_canonical(command: Value) -> Result<String, ApiError> {
    serde_json::to_string(
        &serde_json::from_value::<Push>(command)
            .map_err(|_| ApiError::bad_request("invalid_decision_command"))?,
    )
    .map_err(|_| ApiError::internal())
}

fn record_sync_command(
    tx: &Transaction<'_>,
    device: Device,
    command: Value,
) -> Result<Reply, ApiError> {
    push(
        tx,
        device,
        serde_json::from_value(command)
            .map_err(|_| ApiError::bad_request("invalid_decision_command"))?,
    )
}

fn record_local_candidate(base: &Value, command: &Value) -> Value {
    let mut local = if base.is_null() {
        json!({"id": command["record_id"], "version": command["base_version"], "deleted": false})
    } else {
        base.clone()
    };
    let op = &command["operation"];
    match op["type"].as_str().unwrap_or("") {
        "put" => local["content"] = op["content"].clone(),
        "delete" => {
            local["deleted"] = json!(true);
            local["content"] = Value::Null;
        }
        _ => return json!({"candidate_kind": "explicit_command", "base": base, "operation": op}),
    }
    local
}

pub(crate) const RECORD_ENTITY: EntityAdapter = EntityAdapter {
    entity_type: "record",
    scope: Scope::All,
    min_schema: 4,
    sync_id_column: "record_id",
    command_id_field: "record_id",
    request_table: "sync_requests",
    sync_columns: &[(4, "record_id"), (4, "content")],
    decode_sync_row: decode_record_sync_row,
    sync_canonical: record_sync_canonical,
    sync_command: record_sync_command,
    local_candidate: record_local_candidate,
    validate_decision: None,
    validate_current: None,
    recheck_decision_on_apply: false,
    check_backup_decision_current: None,
    dedicated_channel_reject: None,
    redact_conflict_detail: None,
    enrich_conflict_detail: None,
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ack {
    cursor: i64,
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
    conflicts::capture(
        transaction,
        &device.device_id,
        &RECORD_ENTITY,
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
