//! Material HTTP handlers, transactional mutation commands, queries, and storage helpers.
use super::{Kind, MAX_FILE_BYTES, Mutation, Operation, Snapshot, valid_hash};
use crate::core::{
    http::{ApiError, Reply, json_bytes},
    identity::{self, Credential, Device, Scope, valid_id},
    storage::Database,
    sync,
};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{
        DefaultBodyLimit, Path, Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::{HeaderMap, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use rusqlite::{Connection, OptionalExtension, Row, Transaction};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, sync::Arc};

const LIST_RESPONSE_BYTES: usize = 1024 * 1024;
// Covers the field names, punctuation, a 64-byte ASCII cursor and an i64 sequence.
const LIST_ENVELOPE_BYTES: usize = 256;

pub(crate) const LIST_SQL: &str = "SELECT id,kind,version,deleted,data FROM material_entries WHERE deleted=0 AND (?1 IS NULL OR kind=?1) AND (?2 IS NULL OR json_extract(data,'$.collection')=?2) AND (?3 IS NULL OR EXISTS(SELECT 1 FROM json_each(data,'$.tags') WHERE value=?3)) AND id>?4 COLLATE BINARY AND (?5='' OR instr(lower(json_extract(data,'$.title')||' '||json_extract(data,'$.collection')||' '||json_extract(data,'$.content')||' '||coalesce(json_extract(data,'$.url'),'')||' '||coalesce(json_extract(data,'$.file.filename'),'')),?5)>0 OR EXISTS(SELECT 1 FROM json_each(data,'$.tags') WHERE instr(lower(value),?5)>0)) ORDER BY id COLLATE BINARY LIMIT ?6";

pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/materials/entries", get(list_handler))
        .route("/materials/entries/{id}", get(read_handler))
        .route("/materials/commands", post(command_handler))
        .route("/materials/blobs/{hash}", get(download_handler))
        // A 64 KiB UTF-8 note can expand up to sixfold as escaped JSON.
        .layer(DefaultBodyLimit::max(512 * 1024))
        .merge(
            Router::new()
                .route("/materials/blobs", post(upload_handler))
                .layer(DefaultBodyLimit::max(MAX_FILE_BYTES)),
        )
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct ListQuery {
    kind: Option<Kind>,
    collection: Option<String>,
    tag: Option<String>,
    q: Option<String>,
    after: Option<String>,
    limit: Option<u16>,
}

async fn list_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    q: Result<Query<ListQuery>, QueryRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    identity::authorized_read(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Material)?;
        let Query(q) = q.map_err(|_| ApiError::bad_request("invalid_query"))?;
        list(tx, q)
    })
    .await
}
async fn read_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    identity::authorized_read(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Material)?;
        read(tx, &id)
    })
    .await
}
async fn command_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<Mutation>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    identity::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Material)?;
        let Json(body) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(tx, device, body)
    })
    .await
}
async fn upload_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    identity::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Material)?;
        if headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            != Some("application/octet-stream")
        {
            return Err(ApiError::bad_request("material_blob_content_type"));
        }
        if device.sync_scope.as_str() != "all" && device.baseline_required {
            return Err(ApiError::conflict("baseline_required"));
        }
        Ok(Reply::ok(put_blob(tx, &bytes)?))
    })
    .await
}
async fn download_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    Path(hash): Path<String>,
) -> Result<Response, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    let bytes = identity::authorized_read(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Material)?;
        blob(tx, &hash)
    })
    .await?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream"),
            (header::CONTENT_DISPOSITION, "attachment"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        bytes,
    )
        .into_response())
}

pub(super) fn mutate(
    tx: &Transaction<'_>,
    device: Device,
    mut request: Mutation,
) -> Result<Reply, ApiError> {
    device.sync_scope.check(Scope::Material)?;
    if device.baseline_required {
        return Err(ApiError::conflict("baseline_required"));
    }
    request.normalize().map_err(ApiError::bad_request)?;
    let canonical = serde_json::to_string(&request).map_err(|_| ApiError::internal())?;
    let cached=tx.query_row("SELECT request_json,response_status,response_json FROM material_requests WHERE device_id=?1 AND request_id=?2",(&device.device_id,&request.request_id),|r|Ok((r.get::<_,String>(0)?,r.get::<_,u16>(1)?,r.get::<_,String>(2)?))).optional()?;
    if let Some((old, status, body)) = cached {
        if old != canonical {
            return Err(ApiError::conflict("idempotency_key_reused"));
        }
        return Reply::from_cached(status, &body);
    }
    let current = load(tx, &request.material_id)?;
    let blobs = blobs_for(tx, &request)?;
    let reference = sequence(tx)?;
    let reply = match request.apply(current.as_ref(), &blobs) {
        Ok(next) => {
            let sequence = store(tx, &device.device_id, &next)?;
            Reply::ok(json!({"material":next,"sequence":sequence}))
        }
        Err("material_blob_unavailable") => {
            return Err(ApiError::bad_request("material_blob_unavailable"));
        }
        Err("version_exhausted") => return Err(ApiError::conflict("version_exhausted")),
        Err(code) => Reply::conflict(json!({"error":code,"current":current})),
    };
    crate::core::sync::conflicts::capture(
        tx,
        &device.device_id,
        &super::SYNC_ENTITY,
        &canonical,
        &reply,
    )?;
    tx.execute("INSERT INTO material_requests(device_id,request_id,request_json,response_status,response_json,reference_sequence) VALUES(?1,?2,?3,?4,?5,?6)",(&device.device_id,&request.request_id,canonical,reply.status.as_u16(),reply.body.to_string(),reference))?;
    Ok(reply)
}

fn read(c: &Connection, id: &str) -> Result<Reply, ApiError> {
    if !valid_id(id) {
        return Err(ApiError::bad_request("invalid_material_id"));
    }
    let material = load(c, id)?.ok_or_else(|| ApiError::not_found("material_not_found"))?;
    Ok(Reply::ok(
        json!({"material":material,"sequence":sequence(c)?}),
    ))
}
fn list(c: &Connection, q: ListQuery) -> Result<Reply, ApiError> {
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
    let mut stmt = c.prepare(LIST_SQL)?;
    let mut rows = stmt.query(rusqlite::params![
        q.kind.map(Kind::as_str),
        q.collection,
        q.tag,
        q.after.as_deref().unwrap_or(""),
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
        let item_bytes = json_bytes(&snapshot)? + usize::from(!items.is_empty());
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
    let mut body = json!({"next_after":next_after,"has_more":has_more,"sequence":sequence(c)?});
    // Move the already converted objects into the envelope without cloning their content.
    body["items"] = Value::Array(items);
    Ok(Reply::ok(body))
}

impl Snapshot {
    pub(crate) fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let kind = match row.get::<_, String>(1)?.as_str() {
            "note" => Kind::Note,
            "file" => Kind::File,
            "bookmark" => Kind::Bookmark,
            _ => return Err(rusqlite::Error::InvalidQuery),
        };
        Ok(Self {
            id: row.get(0)?,
            kind,
            version: row.get(2)?,
            deleted: row.get(3)?,
            data: row
                .get::<_, Option<String>>(4)?
                .map(|s| serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery))
                .transpose()?,
        })
    }
}
fn load(c: &Connection, id: &str) -> Result<Option<Snapshot>, ApiError> {
    Ok(c.query_row(
        "SELECT id,kind,version,deleted,data FROM material_entries WHERE id=?1",
        [id],
        Snapshot::from_row,
    )
    .optional()?)
}
fn sequence(c: &Connection) -> Result<i64, ApiError> {
    Ok(c.query_row(
        "SELECT coalesce(max(sequence),0) FROM sync_changes",
        [],
        |r| r.get(0),
    )?)
}
fn store(tx: &Transaction<'_>, device: &str, s: &Snapshot) -> Result<i64, ApiError> {
    let data = s
        .data
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|_| ApiError::internal())?;
    tx.execute("INSERT INTO material_entries(id,kind,version,deleted,data) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(id) DO UPDATE SET kind=excluded.kind,version=excluded.version,deleted=excluded.deleted,data=excluded.data",(&s.id,s.kind.as_str(),s.version,s.deleted,data))?;
    tx.execute("INSERT INTO sync_changes(entity_type,material_id,version,deleted,material_data,device_id) VALUES('material',?1,?2,?3,?4,?5)",(&s.id,s.version,s.deleted,serde_json::to_string(s).map_err(|_|ApiError::internal())?,device))?;
    Ok(tx.last_insert_rowid())
}
fn blobs_for(c: &Connection, r: &Mutation) -> Result<BTreeMap<String, u64>, ApiError> {
    let data = match &r.operation {
        Operation::Create { data, .. } | Operation::Replace { data } => Some(data),
        Operation::Delete {} => None,
    };
    let mut blobs = BTreeMap::new();
    if let Some(file) = data.and_then(|d| d.file.as_ref())
        && let Some(n) = c
            .query_row(
                "SELECT byte_length FROM material_blobs WHERE hash=?1",
                [&file.hash],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
    {
        blobs.insert(
            file.hash.clone(),
            u64::try_from(n).map_err(|_| ApiError::internal())?,
        );
    }
    Ok(blobs)
}
fn hash_bytes(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn put_blob(tx: &Transaction<'_>, bytes: &[u8]) -> Result<Value, ApiError> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(ApiError::bad_request("material_file_too_large"));
    }
    let hash = hash_bytes(bytes);
    tx.execute("INSERT INTO material_blobs(hash,byte_length,bytes) VALUES(?1,?2,?3) ON CONFLICT(hash) DO NOTHING",(&hash,bytes.len() as i64,bytes))?;
    let n: i64 = tx.query_row(
        "SELECT byte_length FROM material_blobs WHERE hash=?1",
        [&hash],
        |r| r.get(0),
    )?;
    if n != bytes.len() as i64 {
        return Err(ApiError::internal());
    }
    Ok(json!({"hash":hash,"bytes":bytes.len()}))
}
fn blob(c: &Connection, hash: &str) -> Result<Vec<u8>, ApiError> {
    if !valid_hash(hash) {
        return Err(ApiError::bad_request("invalid_material_blob_hash"));
    }
    c.query_row(
        "SELECT bytes FROM material_blobs WHERE hash=?1",
        [hash],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(|| ApiError::not_found("material_blob_not_found"))
}
