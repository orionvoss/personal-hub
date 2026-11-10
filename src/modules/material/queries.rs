use super::{model::*, storage};
use crate::core::{
    http::{ApiError, Reply},
    identity::valid_id,
};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Value, json};

const LIST_RESPONSE_BYTES: usize = 1024 * 1024;
// Covers the field names, punctuation, a 64-byte ASCII cursor and an i64 sequence.
const LIST_ENVELOPE_BYTES: usize = 256;

#[derive(Default)]
struct JsonSize(usize);

impl std::io::Write for JsonSize {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 += bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct List {
    pub(crate) kind: Option<Kind>,
    pub(crate) collection: Option<String>,
    pub(crate) tag: Option<String>,
    pub(crate) q: Option<String>,
    pub(crate) after: Option<String>,
    pub(crate) limit: Option<u16>,
}
pub(crate) fn read(c: &Connection, id: &str) -> Result<Reply, ApiError> {
    if !valid_id(id) {
        return Err(ApiError::bad_request("invalid_material_id"));
    }
    let material =
        storage::load(c, id)?.ok_or_else(|| ApiError::not_found("material_not_found"))?;
    Ok(Reply::ok(
        json!({"material":material,"sequence":storage::sequence(c)?}),
    ))
}
pub(crate) fn list(c: &Connection, q: List) -> Result<Reply, ApiError> {
    let limit = q.limit.unwrap_or(25);
    if !(1..=100).contains(&limit)
        || q.after.as_ref().is_some_and(|v| !valid_id(v))
        || q.collection
            .as_ref()
            .is_some_and(|v| v.len() > 128 || v.chars().any(char::is_control))
        || q.tag
            .as_ref()
            .is_some_and(|v| v.len() > 64 || v.chars().any(char::is_control))
        || q.q
            .as_ref()
            .is_some_and(|v| v.len() > 256 || v.contains('\0'))
    {
        return Err(ApiError::bad_request("invalid_material_query"));
    }
    let query = q.q.unwrap_or_default().trim().to_ascii_lowercase();
    let mut stmt=c.prepare("SELECT id,kind,version,deleted,data FROM material_entries WHERE deleted=0 AND (?1 IS NULL OR kind=?1) AND (?2 IS NULL OR json_extract(data,'$.collection')=?2) AND (?3 IS NULL OR EXISTS(SELECT 1 FROM json_each(data,'$.tags') WHERE value=?3)) AND (?4 IS NULL OR id>?4 COLLATE BINARY) AND (?5='' OR instr(lower(json_extract(data,'$.title')||' '||json_extract(data,'$.collection')||' '||json_extract(data,'$.content')||' '||coalesce(json_extract(data,'$.url'),'')||' '||coalesce(json_extract(data,'$.file.filename'),'')),?5)>0 OR EXISTS(SELECT 1 FROM json_each(data,'$.tags') WHERE instr(lower(value),?5)>0)) ORDER BY id COLLATE BINARY LIMIT ?6")?;
    let mut rows = stmt.query(rusqlite::params![
        q.kind.map(Kind::as_str),
        q.collection,
        q.tag,
        q.after,
        query,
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
        let mut size = JsonSize::default();
        serde_json::to_writer(&mut size, &snapshot).map_err(|_| ApiError::internal())?;
        let item_bytes = size.0 + usize::from(!items.is_empty());
        if response_bytes + item_bytes > LIST_RESPONSE_BYTES {
            // Every valid maximum-size snapshot fits alone, including JSON escaping.
            if items.is_empty() {
                return Err(ApiError::internal());
            }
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
        json!({"next_after":next_after,"has_more":has_more,"sequence":storage::sequence(c)?});
    // Move the already converted objects into the envelope without cloning their content.
    body["items"] = Value::Array(items);
    Ok(Reply::ok(body))
}
