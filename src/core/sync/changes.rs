use super::model::{Ack, Pull};
use crate::core::{
    http::{ApiError, Reply, json_bytes},
    identity::Device,
};
use rusqlite::Transaction;
use serde_json::{Value, json};

const PAGE_RESPONSE_BYTES: usize = 1024 * 1024;
// Field names, punctuation, boolean and two i64 cursors fit within this reserve.
const PAGE_ENVELOPE_BYTES: usize = 256;

fn high_watermark(transaction: &Transaction<'_>) -> Result<i64, ApiError> {
    Ok(transaction.query_row(
        "SELECT coalesce(max(sequence), 0) FROM sync_changes",
        [],
        |row| row.get(0),
    )?)
}

pub(super) fn pull(
    transaction: &Transaction<'_>,
    device: Device,
    query: Pull,
) -> Result<Reply, ApiError> {
    if !device.sync_scope.is_all() {
        return Err(ApiError::conflict("module_sync_required"));
    }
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
        "SELECT sequence, record_id, version, deleted, content, device_id, entity_type, todo_id, title, completed, event_id, event_data, series_id, series_data, deadline, plan, finance_id, finance_data, project_id, project_data, relations, todo_extra_plans, todo_completed_at, todo_source, todo_skipped, todo_series_id, todo_series_data, vault_id, vault_data, mail_id, mail_data, material_id, material_data
         FROM sync_changes WHERE sequence>?1 ORDER BY sequence ASC LIMIT ?2",
    )?;
    let mut rows = statement.query((query.after, query.limit as i64 + 1))?;
    let mut changes = Vec::new();
    let mut response_bytes = PAGE_ENVELOPE_BYTES;
    let mut has_more = false;
    while let Some(row) = rows.next()? {
        if changes.len() == query.limit {
            has_more = true;
            break;
        }
        let change = super::snapshots::from_row(row)?;
        let item_bytes = json_bytes(&change)? + usize::from(!changes.is_empty());
        // A whole oversized historical change must still advance the cursor.
        // Later rows remain unacknowledged and are read again on the next page.
        if !changes.is_empty() && response_bytes + item_bytes > PAGE_RESPONSE_BYTES {
            has_more = true;
            break;
        }
        response_bytes += item_bytes;
        changes.push(change);
    }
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
    let mut body = json!({
        "next_cursor": next_cursor, "has_more": has_more, "high_watermark": high
    });
    body["changes"] = Value::Array(changes);
    Ok(Reply::ok(body))
}

pub(super) fn ack(
    transaction: &Transaction<'_>,
    device: Device,
    request: Ack,
) -> Result<Reply, ApiError> {
    if !device.sync_scope.is_all() {
        return Err(ApiError::conflict("module_sync_required"));
    }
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
