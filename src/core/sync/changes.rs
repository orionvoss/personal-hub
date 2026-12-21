//! Unified history paging, scoped module streams, and read-only snapshot row projection.
use super::{EntityAdapter, Pull, find_entity};
use crate::core::{
    http::{ApiError, Reply, json_bytes},
    identity::{Device, Scope},
};
use rusqlite::{Row, Transaction, params};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const PAGE_RESPONSE_BYTES: usize = 1024 * 1024;
// Field names, punctuation, boolean and two i64 cursors fit within this reserve.
const PAGE_ENVELOPE_BYTES: usize = 256;

pub(crate) const MODULE_PROTOCOL: u8 = 3;
const MODULE_PAGE_BYTES: usize = 1024 * 1024;
const MODULE_ENVELOPE_BYTES: usize = 384;

fn select_columns<'a>(entities: impl Iterator<Item = &'a &'a EntityAdapter>) -> String {
    let mut columns = vec!["sequence", "version", "deleted", "device_id", "entity_type"];
    let mut seen = BTreeSet::new();
    for entity in entities {
        for &column in entity.sync_columns {
            if seen.insert(column) {
                columns.push(column);
            }
        }
    }
    columns.join(", ")
}

fn module_scope_expr(entities: &[&EntityAdapter]) -> String {
    let mut branches = Vec::new();
    for scope in Scope::ALL.iter().copied().filter(|s| !s.is_all()) {
        let grouped: Vec<_> = entities
            .iter()
            .filter(|e| e.scope == scope && e.entity_type != scope.as_str())
            .map(|e| format!("'{}'", e.entity_type))
            .collect();
        if !grouped.is_empty() {
            branches.push(format!(
                "WHEN entity_type IN ({}) THEN '{}'",
                grouped.join(","),
                scope.as_str()
            ));
        }
    }
    if branches.is_empty() {
        "entity_type".to_owned()
    } else {
        format!("CASE {} ELSE entity_type END", branches.join(" "))
    }
}

pub(crate) fn module_select_sql(entities: &[&EntityAdapter], scope: Scope) -> String {
    let columns = select_columns(entities.iter().filter(|e| e.scope == scope));
    let expr = module_scope_expr(entities);
    format!(
        "SELECT {columns} FROM sync_changes WHERE sequence>?1 AND sequence<=?2 AND ({expr})=?3 ORDER BY sequence ASC LIMIT ?4"
    )
}

pub(crate) fn high_watermark(transaction: &Transaction<'_>) -> Result<i64, ApiError> {
    Ok(transaction.query_row(
        "SELECT coalesce(max(sequence), 0) FROM sync_changes",
        [],
        |row| row.get(0),
    )?)
}

pub(super) fn pull(
    transaction: &Transaction<'_>,
    entities: &'static [&'static EntityAdapter],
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
    let columns = select_columns(entities.iter());
    let sql = format!(
        "SELECT {columns} FROM sync_changes WHERE sequence>?1 ORDER BY sequence ASC LIMIT ?2"
    );
    let mut statement = transaction.prepare(&sql)?;
    let mut rows = statement.query((query.after, query.limit as i64 + 1))?;
    let mut changes = Vec::new();
    let mut response_bytes = PAGE_ENVELOPE_BYTES;
    let mut has_more = false;
    while let Some(row) = rows.next()? {
        if changes.len() == query.limit {
            has_more = true;
            break;
        }
        let change = from_row(entities, row)?;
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
    let mut body = json!({
        "next_cursor": next_cursor, "has_more": has_more, "high_watermark": high
    });
    body["changes"] = Value::Array(changes);
    Ok(Reply::ok(body))
}

pub(super) fn check_module_request(
    headers: &axum::http::HeaderMap,
    device: &Device,
    scope: Scope,
) -> Result<(), ApiError> {
    if scope.is_all() || scope != device.sync_scope {
        return Err(ApiError::conflict("sync_scope_mismatch"));
    }
    let mut values = headers
        .get_all("x-personal-hub-module-sync-protocol")
        .iter();
    if values.next().and_then(|value| value.to_str().ok())
        != Some(MODULE_PROTOCOL.to_string().as_str())
        || values.next().is_some()
    {
        return Err(ApiError::conflict("module_sync_protocol_upgrade_required"));
    }
    Ok(())
}

pub(super) fn module_pull(
    tx: &Transaction<'_>,
    entities: &'static [&'static EntityAdapter],
    device: Device,
    query: Pull,
) -> Result<Reply, ApiError> {
    if !(1..=200).contains(&query.limit) {
        return Err(ApiError::bad_request("invalid_page_limit"));
    }
    let upper = high_watermark(tx)?;
    if query.after < 0 || query.after > upper {
        return Err(ApiError::bad_request("invalid_cursor"));
    }
    let limit = query.limit + 1;
    let sql = module_select_sql(entities, device.sync_scope);
    let mut stmt = tx.prepare(&sql)?;
    let mut rows = stmt.query(params![
        query.after,
        upper,
        device.sync_scope.as_str(),
        limit as i64
    ])?;
    let mut changes = Vec::new();
    let mut bytes = MODULE_ENVELOPE_BYTES;
    let mut more = false;
    while let Some(row) = rows.next()? {
        if changes.len() == query.limit {
            more = true;
            break;
        }
        let change = from_row(entities, row)?;
        let size = json_bytes(&change)? + usize::from(!changes.is_empty());
        if !changes.is_empty() && bytes + size > MODULE_PAGE_BYTES {
            more = true;
            break;
        }
        bytes += size;
        changes.push(change);
    }
    let next = if more {
        changes
            .last()
            .and_then(|change| change["sequence"].as_i64())
            .ok_or_else(ApiError::internal)?
    } else {
        upper
    };
    let mut body = json!({
        "sync_scope":device.sync_scope, "module_sync_protocol":MODULE_PROTOCOL,
        "next_cursor":next, "has_more":next<upper, "high_watermark":upper
    });
    body["changes"] = Value::Array(changes);
    Ok(Reply::ok(body))
}

// Read-only historical projections; domain rules remain in each domain module.
fn from_row(entities: &'static [&'static EntityAdapter], row: &Row<'_>) -> rusqlite::Result<Value> {
    let kind: String = row.get("entity_type")?;
    let entity = find_entity(entities, &kind).ok_or(rusqlite::Error::InvalidQuery)?;
    let snapshot = (entity.decode_sync_row)(row)?;
    let mut change = json!({
        "sequence": row.get::<_, i64>("sequence")?,
        "entity_type": kind,
        "device_id": row.get::<_, String>("device_id")?,
    });
    change[entity.entity_type] = snapshot;
    Ok(change)
}
