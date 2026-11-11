//! Explicit module-only replication. Legacy protocol-14 streams stay complete.
use super::model::{Ack, Pull};
use crate::core::{
    http::{ApiError, Reply, json_bytes},
    identity::{Device, Scope},
};
use axum::http::HeaderMap;
use rusqlite::{Transaction, params};
use serde_json::{Value, json};

pub(crate) const MODULE_PROTOCOL: u8 = 2;
const PAGE_BYTES: usize = 1024 * 1024;
const ENVELOPE_BYTES: usize = 384;
const SELECT: &str =
    "SELECT sequence, record_id, version, deleted, content, device_id, entity_type, todo_id, title, completed, event_id, event_data, series_id, series_data, deadline, plan, finance_id, finance_data, project_id, project_data, relations, todo_extra_plans, todo_completed_at, todo_source, todo_skipped, todo_series_id, todo_series_data, vault_id, vault_data, mail_id, mail_data, material_id, material_data
     FROM sync_changes WHERE sequence>?1 AND sequence<=?2
       AND (CASE WHEN entity_type IN ('todo','event','series','project','todo_series')
         THEN 'time' ELSE entity_type END)=?3
     ORDER BY sequence ASC LIMIT ?4";

pub(super) fn check_request(
    headers: &HeaderMap,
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

pub(super) fn pull(tx: &Transaction<'_>, device: Device, query: Pull) -> Result<Reply, ApiError> {
    if !(1..=200).contains(&query.limit) {
        return Err(ApiError::bad_request("invalid_page_limit"));
    }
    if query.after != device.acknowledged_cursor {
        return Err(ApiError::conflict("module_sync_cursor_mismatch"));
    }
    let high: i64 = tx.query_row(
        "SELECT coalesce(max(sequence),0) FROM sync_changes",
        [],
        |r| r.get(0),
    )?;
    let upper = if device.baseline_required {
        device.baseline_target
    } else {
        high
    };
    if query.after < 0 || query.after > upper || upper > high {
        return Err(ApiError::bad_request("invalid_cursor"));
    }
    // -1 means no outstanding page. An empty delivered page may end exactly at
    // acknowledged_cursor, so equality cannot represent "already acknowledged".
    let replay = device.baseline_seen_cursor >= 0;
    let end = if replay {
        device.baseline_seen_cursor
    } else {
        upper
    };
    if end < query.after || end > upper {
        return Err(ApiError::internal());
    }
    let limit = if replay { 201 } else { query.limit + 1 };
    let mut stmt = tx.prepare(SELECT)?;
    let mut rows = stmt.query(params![
        query.after,
        end,
        device.sync_scope.as_str(),
        limit as i64
    ])?;
    let mut changes = Vec::new();
    let mut bytes = ENVELOPE_BYTES;
    let mut more = false;
    while let Some(row) = rows.next()? {
        if replay && changes.len() == 200 {
            return Err(ApiError::internal());
        }
        if !replay && changes.len() == query.limit {
            more = true;
            break;
        }
        let change = super::snapshots::from_row(row)?;
        let size = json_bytes(&change)? + usize::from(!changes.is_empty());
        if !replay && !changes.is_empty() && bytes + size > PAGE_BYTES {
            more = true;
            break;
        }
        bytes += size;
        changes.push(change);
    }
    let next = if replay {
        end
    } else if more {
        changes
            .last()
            .and_then(|change| change["sequence"].as_i64())
            .ok_or_else(ApiError::internal)?
    } else {
        upper
    };
    if !replay {
        tx.execute(
            "UPDATE devices SET baseline_seen_cursor=?1 WHERE id=?2",
            (next, &device.device_id),
        )?;
    }
    let mut body = json!({
        "sync_scope":device.sync_scope, "module_sync_protocol":MODULE_PROTOCOL,
        "next_cursor":next, "has_more":next<upper, "high_watermark":upper
    });
    body["changes"] = Value::Array(changes);
    Ok(Reply::ok(body))
}

pub(super) fn ack(tx: &Transaction<'_>, device: Device, request: Ack) -> Result<Reply, ApiError> {
    let delivered = device.baseline_seen_cursor;
    if request.cursor == device.acknowledged_cursor && request.cursor != delivered {
        // A replay of an old ACK must not discard the next unacknowledged page,
        // nor bypass an initially empty baseline that has not been pulled.
        return Ok(Reply::ok(json!({"acknowledged_cursor":request.cursor})));
    }
    if delivered < 0 || request.cursor != delivered {
        return Err(ApiError::conflict("module_sync_cursor_mismatch"));
    }
    tx.execute(
        "UPDATE devices SET acknowledged_cursor=?1,baseline_seen_cursor=-1,
         baseline_required=CASE WHEN ?1>=baseline_target THEN 0 ELSE baseline_required END WHERE id=?2",
        (request.cursor, &device.device_id),
    )?;
    Ok(Reply::ok(json!({"acknowledged_cursor":request.cursor})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_stream_queries_seek_their_scope_and_sequence_without_sorting() {
        let mut connection = rusqlite::Connection::open_in_memory().unwrap();
        crate::core::storage::upgrade(&mut connection).unwrap();
        for scope in [
            Scope::Time,
            Scope::Finance,
            Scope::Material,
            Scope::Mail,
            Scope::Vault,
        ] {
            let plan: Vec<String> = connection
                .prepare(&format!("EXPLAIN QUERY PLAN {SELECT}"))
                .unwrap()
                .query_map(params![7, 100, scope.as_str(), 201], |row| row.get(3))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap();
            assert!(
                plan.iter().any(|step| step.starts_with("SEARCH ")
                    && step.contains("sync_changes_module_sequence")
                    && step.contains("<expr>=?")),
                "{scope:?} must seek its own history: {plan:?}"
            );
            assert!(
                plan.iter()
                    .all(|step| !step.contains("TEMP B-TREE") && !step.starts_with("SCAN ")),
                "{scope:?} must preserve sequence order without scanning or sorting other modules: {plan:?}"
            );
        }
    }
}
