use super::{HEADER_ID, Snapshot, storage};
use crate::core::{
    http::{ApiError, Reply},
    identity::valid_id,
};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::json;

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
    let mut rows=c.prepare("SELECT id,kind,version,deleted,data FROM vault_objects WHERE kind='item' AND (?1 OR deleted=0) AND (?2 IS NULL OR id>?2 COLLATE BINARY) ORDER BY id COLLATE BINARY LIMIT ?3")?.query_map((q.include_deleted,q.after,i64::from(limit)+1),Snapshot::from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    let more = rows.len() > usize::from(limit);
    rows.truncate(usize::from(limit));
    let next = if more {
        rows.last().map(|s| s.id.clone())
    } else {
        None
    };
    Ok(Reply::ok(
        json!({"items":rows,"has_more":more,"next_after":next,"sequence":storage::sequence(c)?}),
    ))
}
