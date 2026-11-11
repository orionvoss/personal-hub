use super::{HEADER_ID, Snapshot, storage};
use crate::core::{
    http::{ApiError, Reply, json_bytes},
    identity::valid_id,
};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Value, json};

const LIST_RESPONSE_BYTES: usize = 1024 * 1024;
// Includes a 64-byte ASCII item cursor, i64 sequence and all envelope fields.
const LIST_ENVELOPE_BYTES: usize = 256;

pub(crate) const LIST_SQL: &str = "SELECT id,kind,version,deleted,data FROM vault_objects WHERE kind='item' AND (?1 OR deleted=0) AND id>?2 COLLATE BINARY ORDER BY id COLLATE BINARY LIMIT ?3";

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(super) struct List {
    pub after: Option<String>,
    pub limit: Option<u16>,
    #[serde(default)]
    pub include_deleted: bool,
}

pub(super) fn status(c: &Connection) -> Result<Reply, ApiError> {
    let initialized: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM vault_objects WHERE id='vault-header')",
        [],
        |r| r.get(0),
    )?;
    let items: i64 = c.query_row(
        "SELECT count(*) FROM vault_objects WHERE kind='item' AND deleted=0",
        [],
        |r| r.get(0),
    )?;
    let conflicts: i64 = c.query_row(
        "SELECT count(*) FROM sync_conflicts WHERE entity_type='vault' AND resolved=0",
        [],
        |r| r.get(0),
    )?;
    Ok(Reply::ok(
        json!({"initialized":initialized,"item_count":items,"unresolved_conflict_count":conflicts,"lock_state":"unknown","sequence":storage::sequence(c)?}),
    ))
}

pub(super) fn header(c: &Connection) -> Result<Reply, ApiError> {
    Ok(Reply::ok(
        json!({"vault":storage::load(c,HEADER_ID)?,"sequence":storage::sequence(c)?}),
    ))
}

pub(super) fn item(c: &Connection, id: &str) -> Result<Reply, ApiError> {
    if !valid_id(id) || id == HEADER_ID {
        return Err(ApiError::bad_request("invalid_vault_item_id"));
    }
    let snapshot =
        storage::load(c, id)?.ok_or_else(|| ApiError::not_found("vault_item_not_found"))?;
    Ok(Reply::ok(
        json!({"vault":snapshot,"sequence":storage::sequence(c)?}),
    ))
}

pub(super) fn list(c: &Connection, q: List) -> Result<Reply, ApiError> {
    let limit = q.limit.unwrap_or(25);
    if !(1..=100).contains(&limit) || q.after.as_deref().is_some_and(|id| !valid_id(id)) {
        return Err(ApiError::bad_request("invalid_vault_query"));
    }
    let mut statement = c.prepare(LIST_SQL)?;
    let mut rows = statement.query((
        q.include_deleted,
        q.after.as_deref().unwrap_or(""),
        i64::from(limit) + 1,
    ))?;
    let mut items = Vec::new();
    let mut response_bytes = LIST_ENVELOPE_BYTES;
    let mut has_more = false;
    while let Some(row) = rows.next()? {
        if items.len() == usize::from(limit) {
            has_more = true;
            break;
        }
        let snapshot = Snapshot::from_row(row)?;
        let item_bytes = json_bytes(&snapshot)? + usize::from(!items.is_empty());
        if response_bytes + item_bytes > LIST_RESPONSE_BYTES {
            // Even a maximum legal ciphertext fits in an otherwise empty page.
            if items.is_empty() {
                return Err(ApiError::internal());
            }
            has_more = true;
            break;
        }
        response_bytes += item_bytes;
        items.push(serde_json::to_value(snapshot).map_err(|_| ApiError::internal())?);
    }
    let next = if has_more {
        items.last().and_then(|item| item["id"].as_str())
    } else {
        None
    };
    let mut body = json!({"has_more":has_more,"next_after":next,"sequence":storage::sequence(c)?});
    body["items"] = Value::Array(items);
    Ok(Reply::ok(body))
}
