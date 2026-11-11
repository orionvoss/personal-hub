//! A bounded, exact-time selection over the complete filtered message query.
use super::list::{LIST_RESPONSE_BYTES, List};
use crate::{
    core::{
        http::{ApiError, Reply, json_bytes},
        identity::valid_id,
    },
    modules::mail::storage,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{cmp::Reverse, collections::BinaryHeap};

// Read only IDs and ordering fields while selecting a page; complete summaries
// and attachment metadata are loaded for at most limit + 1 candidates afterward.
const SQL: &str = "SELECT o.id,json_extract(o.data,'$.received_at'),json_extract(o.data,'$.sent_at'),coalesce(lower(json_extract(o.data,'$.from.address'))=lower(json_extract(a.data,'$.address')),0) FROM mail_objects o LEFT JOIN mail_objects a ON a.id=json_extract(o.data,'$.account_id') AND a.kind='account' AND a.deleted=0 LEFT JOIN mail_message_search s ON s.object_id=o.id WHERE o.kind='message' AND o.deleted=0 AND (?1 IS NULL OR json_extract(o.data,'$.account_id')=?1) AND (?2 IS NULL OR EXISTS(SELECT 1 FROM json_each(o.data,'$.folder_ids') WHERE value=?2)) AND (?3='' OR instr(coalesce(s.text,lower(coalesce(json_extract(o.data,'$.subject'),''))),?3)>0) AND (?4 IS NULL OR EXISTS(SELECT 1 FROM json_each(o.data,'$.local.tags') WHERE value=?4)) AND (?5 IS NULL OR json_extract(o.data,'$.local.archived')=?5) AND (?6 IS NULL OR json_extract(o.data,'$.is_read')=?6)";

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
struct Key {
    // Reverse makes newest first and None last; ID remains BINARY ascending.
    time: Reverse<Option<(i64, u32)>>,
    id: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    version: u8,
    sequence: i64,
    scope: String,
    key: Key,
}

fn instant(value: Option<&str>) -> Result<Option<(i64, u32)>, ApiError> {
    value
        .map(|s| {
            chrono::DateTime::parse_from_rfc3339(s)
                .map(|t| (t.timestamp(), t.timestamp_subsec_nanos()))
                .map_err(|_| ApiError::internal())
        })
        .transpose()
}

fn scope(c: &Connection, q: &List, query: &str) -> Result<String, ApiError> {
    let generation: String = c.query_row(
        "SELECT generation FROM sync_history WHERE singleton=1",
        [],
        |r| r.get(0),
    )?;
    Ok(storage::hash_bytes(
        json!([
            generation,
            q.account_id,
            q.folder_id,
            query,
            q.tag,
            q.archived,
            q.is_read
        ])
        .to_string()
        .as_bytes(),
    ))
}

fn decode(value: &str) -> Result<Cursor, ApiError> {
    let invalid = || ApiError::bad_request("invalid_mail_cursor");
    if value.len() > 1024 {
        return Err(invalid());
    }
    let bytes = URL_SAFE_NO_PAD.decode(value).map_err(|_| invalid())?;
    let cursor: Cursor = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    if cursor.version != 1
        || cursor.sequence < 0
        || !valid_id(&cursor.key.id)
        || cursor.scope.len() != 64
        || cursor
            .key
            .time
            .0
            .is_some_and(|(_, nanos)| nanos >= 2_000_000_000)
    {
        return Err(invalid());
    }
    Ok(cursor)
}

pub(super) fn list(c: &Connection, q: List) -> Result<Reply, ApiError> {
    let limit = q.limit.unwrap_or(25);
    if !(1..=100).contains(&limit)
        || [&q.account_id, &q.folder_id]
            .iter()
            .any(|v| v.as_ref().is_some_and(|s| !valid_id(s)))
        || q.q.as_ref().is_some_and(|s| s.len() > 256)
        || q.tag.as_ref().is_some_and(|s| s.len() > 64)
    {
        return Err(ApiError::bad_request("invalid_mail_query"));
    }
    let query =
        q.q.as_deref()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
    let scope = scope(c, &q, &query)?;
    let high = storage::high(c)?;
    let after = q.after.as_deref().map(decode).transpose()?;
    let sequence = if let Some(cursor) = &after {
        if cursor.scope != scope {
            return Err(ApiError::bad_request("invalid_mail_cursor"));
        }
        // Any message mutation may change filtering or order; an account update
        // may change whether its sender is recognized as the owner. Never append
        // pages from different views. Unrelated domain and draft writes are safe.
        let changed: bool = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM sync_changes WHERE sequence>?1 AND entity_type='mail' AND json_extract(mail_data,'$.kind') IN ('message','account'))",
            [cursor.sequence], |r| r.get(0),
        )?;
        if cursor.sequence > high || changed {
            return Err(ApiError::conflict("mail_list_changed"));
        }
        cursor.sequence
    } else {
        high
    };
    let mut statement = c.prepare(SQL)?;
    let mut rows = statement.query(rusqlite::params![
        q.account_id,
        q.folder_id,
        query,
        q.tag,
        q.archived,
        q.is_read
    ])?;
    let mut selected = BinaryHeap::with_capacity(usize::from(limit) + 2);
    while let Some(row) = rows.next()? {
        let received: Option<String> = row.get(1)?;
        let sent: Option<String> = row.get(2)?;
        let outgoing: bool = row.get(3)?;
        let timestamp = if outgoing {
            sent.as_deref().or(received.as_deref())
        } else {
            received.as_deref().or(sent.as_deref())
        };
        let key = Key {
            time: Reverse(instant(timestamp)?),
            id: row.get(0)?,
        };
        if after.as_ref().is_some_and(|cursor| key <= cursor.key) {
            continue;
        }
        selected.push(key);
        if selected.len() > usize::from(limit) + 1 {
            selected.pop();
        }
    }
    let selected = selected.into_sorted_vec();
    let mut items = Vec::new();
    let mut response_bytes = 1024; // bounded opaque cursor plus response envelope
    let mut last = None;
    let mut has_more = false;
    for key in selected {
        if items.len() == usize::from(limit) {
            has_more = true;
            break;
        }
        let snapshot = storage::load(c, &key.id)?.ok_or_else(ApiError::internal)?;
        let bytes = json_bytes(&snapshot)? + usize::from(!items.is_empty());
        if !items.is_empty() && response_bytes + bytes > LIST_RESPONSE_BYTES {
            has_more = true;
            break;
        }
        response_bytes += bytes;
        items.push(snapshot);
        last = Some(key);
    }
    let next_after = if has_more {
        let cursor = Cursor {
            version: 1,
            sequence,
            scope,
            key: last.ok_or_else(ApiError::internal)?,
        };
        Some(URL_SAFE_NO_PAD.encode(serde_json::to_vec(&cursor).map_err(|_| ApiError::internal())?))
    } else {
        None
    };
    Ok(Reply::ok(
        json!({"items":items,"next_after":next_after,"has_more":has_more,"sequence":high}),
    ))
}
