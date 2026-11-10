use super::model::{Ack, Pull};
use crate::core::{
    http::{ApiError, Reply},
    identity::Device,
};
use rusqlite::Transaction;
use serde_json::{Value, json};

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
    let mut changes: Vec<Value> = statement
        .query_map(
            (query.after, query.limit as i64 + 1),
            super::snapshots::from_row,
        )?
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

pub(super) fn ack(
    transaction: &Transaction<'_>,
    device: Device,
    request: Ack,
) -> Result<Reply, ApiError> {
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
