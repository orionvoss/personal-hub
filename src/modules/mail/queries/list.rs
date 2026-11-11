use super::super::{Kind, Snapshot, storage};
use crate::core::{
    http::{ApiError, Reply, json_bytes},
    identity::valid_id,
};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Value, json};

pub(super) const LIST_RESPONSE_BYTES: usize = 1024 * 1024;
// Includes an ASCII ID cursor, i64 sequence and the remaining envelope fields.
const LIST_ENVELOPE_BYTES: usize = 256;

pub(crate) const LIST_SQL: &str = "SELECT o.id,o.kind,o.version,o.deleted,o.data FROM mail_objects o LEFT JOIN mail_message_search s ON s.object_id=o.id WHERE o.kind=?1 AND o.deleted=0 AND (o.kind!='folder' OR json_extract(o.data,'$.remote_missing')=0) AND (?2 IS NULL OR json_extract(o.data,'$.account_id')=?2 OR(o.kind='account' AND o.id=?2)) AND o.id>?3 COLLATE BINARY AND (?4 IS NULL OR EXISTS(SELECT 1 FROM json_each(o.data,'$.folder_ids') WHERE value=?4)) AND (?5='' OR instr(coalesce(s.text,lower(coalesce(json_extract(o.data,'$.subject'),'')||' '||coalesce(json_extract(o.data,'$.body_text'),''))),?5)>0) AND (?6 IS NULL OR EXISTS(SELECT 1 FROM json_each(o.data,'$.local.tags') WHERE value=?6)) AND (?7 IS NULL OR json_extract(o.data,'$.local.archived')=?7) AND (?8 IS NULL OR json_extract(o.data,'$.is_read')=?8) ORDER BY o.id COLLATE BINARY LIMIT ?9";

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct List {
    pub(crate) account_id: Option<String>,
    pub(crate) folder_id: Option<String>,
    pub(crate) q: Option<String>,
    pub(crate) tag: Option<String>,
    pub(crate) archived: Option<bool>,
    pub(crate) is_read: Option<bool>,
    pub(crate) after: Option<String>,
    pub(crate) limit: Option<u16>,
}

pub(crate) fn list(c: &Connection, kind: Kind, q: List) -> Result<Reply, ApiError> {
    if kind == Kind::Message {
        return super::messages::list(c, q);
    }
    let limit = q.limit.unwrap_or(25);
    if !(1..=100).contains(&limit)
        || [&q.account_id, &q.folder_id, &q.after]
            .iter()
            .any(|v| v.as_ref().is_some_and(|s| !valid_id(s)))
        || q.q.as_ref().is_some_and(|s| s.len() > 256)
        || q.tag.as_ref().is_some_and(|s| s.len() > 64)
    {
        return Err(ApiError::bad_request("invalid_mail_query"));
    }
    let kind = serde_json::to_value(kind).map_err(|_| ApiError::internal())?;
    let query = q.q.unwrap_or_default().trim().to_ascii_lowercase();
    let mut statement = c.prepare(LIST_SQL)?;
    let mut rows = statement.query(rusqlite::params![
        kind.as_str(),
        q.account_id,
        q.after.as_deref().unwrap_or(""),
        q.folder_id,
        query,
        q.tag,
        q.archived,
        q.is_read,
        i64::from(limit) + 1
    ])?;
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
        // A valid remote object's attachment metadata can itself exceed the
        // target. Return it whole as a singleton so the cursor always advances.
        if !items.is_empty() && response_bytes + item_bytes > LIST_RESPONSE_BYTES {
            has_more = true;
            break;
        }
        response_bytes += item_bytes;
        items.push(serde_json::to_value(snapshot).map_err(|_| ApiError::internal())?);
    }
    let next_after = if has_more {
        items.last().and_then(|item| item["id"].as_str())
    } else {
        None
    };
    let mut body =
        json!({"next_after":next_after,"has_more":has_more,"sequence":storage::high(c)?});
    body["items"] = Value::Array(items);
    Ok(Reply::ok(body))
}
