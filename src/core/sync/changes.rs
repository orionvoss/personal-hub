//! Unified history paging, scoped module streams, and read-only snapshot row projection.
use super::{EntityAdapter, Pull, find_entity};
use crate::core::{
    http::{ApiError, Reply, json_bytes},
    identity::{OwnerContext, Scope},
};
use rusqlite::{Row, Transaction, params};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const PAGE_RESPONSE_BYTES: usize = 1024 * 1024;
// Field names, punctuation, boolean and two i64 cursors fit within this reserve.
const PAGE_ENVELOPE_BYTES: usize = 256;

const MODULE_PAGE_BYTES: usize = 1024 * 1024;
const MODULE_ENVELOPE_BYTES: usize = 384;

fn select_columns<'a>(entities: impl Iterator<Item = &'a &'a EntityAdapter>) -> String {
    let mut columns = vec![
        "sequence",
        "version",
        "deleted",
        "receipt_namespace",
        "entity_type",
    ];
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

pub(crate) fn module_select_sql(
    entities: &[&EntityAdapter],
    scope: Scope,
    current: bool,
) -> String {
    let columns = select_columns(entities.iter().filter(|e| e.scope == scope));
    let expr = module_scope_expr(entities);
    // Each entity has a unique (object id, version) index.
    let latest = if current {
        let checks = entities.iter().filter(|e| e.scope == scope).map(|entity| {
            let id = entity.sync_columns[0];
            format!("(c.{id} IS NOT NULL AND NOT EXISTS (SELECT 1 FROM object_changes n WHERE n.{id}=c.{id} AND n.version>c.version))")
        }).collect::<Vec<_>>();
        format!(" AND ({})", checks.join(" OR "))
    } else {
        String::new()
    };
    format!(
        "SELECT {columns} FROM object_changes c WHERE sequence>?1 AND sequence<=?2 AND ({expr})=?3{latest} ORDER BY sequence ASC LIMIT ?4"
    )
}

pub(crate) fn high_watermark(transaction: &Transaction<'_>) -> Result<i64, ApiError> {
    Ok(transaction.query_row(
        "SELECT coalesce(max(sequence), 0) FROM object_changes",
        [],
        |row| row.get(0),
    )?)
}

pub(super) fn pull(
    transaction: &Transaction<'_>,
    entities: &'static [&'static EntityAdapter],
    device: OwnerContext,
    query: Pull,
) -> Result<Reply, ApiError> {
    if !device.access_scope.is_all() {
        return Err(ApiError::conflict("module_sync_required"));
    }
    let high = high_watermark(transaction)?;
    if query.current || query.after < 0 || query.after > high {
        return Err(ApiError::bad_request("invalid_cursor"));
    }
    if !(1..=200).contains(&query.limit) {
        return Err(ApiError::bad_request("invalid_page_limit"));
    }
    let columns = select_columns(entities.iter());
    let sql = format!(
        "SELECT {columns} FROM object_changes WHERE sequence>?1 ORDER BY sequence ASC LIMIT ?2"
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
        // The next page starts after the last returned row.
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

pub(super) fn module_pull(
    tx: &Transaction<'_>,
    entities: &'static [&'static EntityAdapter],
    scope: Scope,
    query: Pull,
) -> Result<Reply, ApiError> {
    if !(1..=200).contains(&query.limit) {
        return Err(ApiError::bad_request("invalid_page_limit"));
    }
    // Current-object readers only invalidate cached views for their own module.
    let upper = if query.current {
        let expr = module_scope_expr(entities);
        tx.query_row(
            &format!("SELECT coalesce(max(sequence),0) FROM object_changes WHERE ({expr})=?1"),
            [scope.as_str()],
            |row| row.get(0),
        )?
    } else {
        high_watermark(tx)?
    };
    if query.after < 0 || query.after > upper {
        return Err(ApiError::bad_request("invalid_cursor"));
    }
    let limit = query.limit + 1;
    let sql = module_select_sql(entities, scope, query.current);
    let mut stmt = tx.prepare(&sql)?;
    let mut rows = stmt.query(params![query.after, upper, scope.as_str(), limit as i64])?;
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
        "scope":scope,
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
        "receipt_namespace": row.get::<_, String>("receipt_namespace")?,
    });
    change[entity.entity_type] = snapshot;
    Ok(change)
}
