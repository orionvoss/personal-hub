use rusqlite::{OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    auth::{Device, valid_id},
    http::{ApiError, Reply},
};

pub const PROTOCOL_HEADER: &str = "x-personal-hub-sync-protocol";
pub const PROTOCOL: u8 = 3;

pub const GENERATION_HEADER: &str = "x-personal-hub-generation";

pub fn valid_generation(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

// This runs after authentication and before body/cursor parsing or cache lookup.
pub fn check_generation(headers: &axum::http::HeaderMap, device: &Device) -> Result<(), ApiError> {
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
    if protocol.next().and_then(|value| value.to_str().ok()) != Some("3")
        || protocol.next().is_some()
    {
        return Err(ApiError::conflict("sync_protocol_upgrade_required"));
    }
    Ok(())
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Push {
    pub request_id: String,
    pub record_id: String,
    pub base_version: i64,
    pub operation: Operation,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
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
pub struct Pull {
    #[serde(default)]
    pub after: i64,
    #[serde(default = "default_limit")]
    pub limit: usize,
}

fn default_limit() -> usize {
    100
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ack {
    pub cursor: i64,
}

fn high_watermark(transaction: &Transaction<'_>) -> Result<i64, ApiError> {
    Ok(transaction.query_row(
        "SELECT coalesce(max(sequence), 0) FROM sync_changes",
        [],
        |row| row.get(0),
    )?)
}

pub fn push(
    transaction: &Transaction<'_>,
    device: Device,
    request: Push,
) -> Result<Reply, ApiError> {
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
    transaction.execute(
        "INSERT INTO sync_requests (device_id, request_id, request_json, response_status, response_json)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        (&device.device_id, &request.request_id, request_json, reply.status.as_u16(), reply.body.to_string()),
    )?;
    Ok(reply)
}

pub fn pull(transaction: &Transaction<'_>, device: Device, query: Pull) -> Result<Reply, ApiError> {
    let high = high_watermark(transaction)?;
    if query.after < 0 || query.after > high {
        return Err(ApiError::bad_request("invalid_cursor"));
    }
    if !(1..=200).contains(&query.limit) {
        return Err(ApiError::bad_request("invalid_page_limit"));
    }
    if device.baseline_required && query.after != device.acknowledged_cursor {
        return Err(ApiError::conflict("baseline_required"));
    }
    let mut statement = transaction.prepare(
        "SELECT sequence, record_id, version, deleted, content, device_id, entity_type, todo_id, title, completed, event_id, event_data
         FROM sync_changes WHERE sequence>?1 ORDER BY sequence ASC LIMIT ?2",
    )?;
    let mut changes: Vec<Value> = statement
        .query_map((query.after, query.limit as i64 + 1), |row| {
            let kind: String = row.get(6)?;
            let mut change = json!({
                "sequence": row.get::<_, i64>(0)?,
                "entity_type": kind,
                "device_id": row.get::<_, String>(5)?,
            });
            if kind == "record" {
                change["record"] = json!(Record {
                    id: row.get(1)?,
                    version: row.get(2)?,
                    deleted: row.get(3)?,
                    content: row.get(4)?
                });
            } else if kind == "todo" {
                change["todo"] = json!(crate::time::Todo {
                    id: row.get(7)?,
                    version: row.get(2)?,
                    deleted: row.get(3)?,
                    title: row.get(8)?,
                    completed: row.get(9)?
                });
            } else if kind == "event" {
                let data: Option<String> = row.get(11)?;
                let data = data
                    .map(|s| {
                        serde_json::from_str(&s).map_err(|e| {
                            rusqlite::Error::FromSqlConversionFailure(
                                11,
                                rusqlite::types::Type::Text,
                                Box::new(e),
                            )
                        })
                    })
                    .transpose()?;
                change["event"] = json!(crate::time::events::Event {
                    id: row.get(10)?,
                    version: row.get(2)?,
                    deleted: row.get(3)?,
                    data
                });
            } else {
                return Err(rusqlite::Error::InvalidQuery);
            }
            Ok(change)
        })?
        .collect::<rusqlite::Result<_>>()?;
    let has_more = changes.len() > query.limit;
    changes.truncate(query.limit);
    let next_cursor = changes
        .last()
        .and_then(|change| change["sequence"].as_i64())
        .unwrap_or(query.after);
    if device.baseline_required {
        transaction.execute(
            "UPDATE devices SET baseline_seen_cursor=max(baseline_seen_cursor, ?1) WHERE id=?2",
            (next_cursor, &device.device_id),
        )?;
    }
    Ok(Reply::ok(json!({
        "changes": changes, "next_cursor": next_cursor, "has_more": has_more, "high_watermark": high
    })))
}

pub fn ack(transaction: &Transaction<'_>, device: Device, request: Ack) -> Result<Reply, ApiError> {
    if request.cursor < 0 || request.cursor > high_watermark(transaction)? {
        return Err(ApiError::bad_request("invalid_cursor"));
    }
    if request.cursor < device.acknowledged_cursor {
        return Err(ApiError::conflict("cursor_regression"));
    }
    if device.baseline_required
        && (device.baseline_seen_cursor < 0 || request.cursor > device.baseline_seen_cursor)
    {
        return Err(ApiError::conflict("baseline_required"));
    }
    transaction.execute(
        "UPDATE devices SET acknowledged_cursor=?1,
         baseline_required=CASE WHEN ?1 >= (SELECT baseline_sequence FROM sync_history WHERE singleton=1) THEN 0 ELSE baseline_required END
         WHERE id=?2",
        (request.cursor, &device.device_id),
    )?;
    Ok(Reply::ok(json!({"acknowledged_cursor": request.cursor})))
}
