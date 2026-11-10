use super::{model::*, rules::valid_hash};
use crate::core::http::ApiError;
use rusqlite::{Connection, OptionalExtension, Row, Transaction};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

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
pub(crate) fn load(c: &Connection, id: &str) -> Result<Option<Snapshot>, ApiError> {
    Ok(c.query_row(
        "SELECT id,kind,version,deleted,data FROM material_entries WHERE id=?1",
        [id],
        Snapshot::from_row,
    )
    .optional()?)
}
pub(crate) fn sequence(c: &Connection) -> Result<i64, ApiError> {
    Ok(c.query_row(
        "SELECT coalesce(max(sequence),0) FROM sync_changes",
        [],
        |r| r.get(0),
    )?)
}
pub(crate) fn store(tx: &Transaction<'_>, device: &str, s: &Snapshot) -> Result<i64, ApiError> {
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
pub(crate) fn blobs_for(c: &Connection, r: &Mutation) -> Result<BTreeMap<String, u64>, ApiError> {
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
pub(crate) fn hash_bytes(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
pub(crate) fn put_blob(tx: &Transaction<'_>, bytes: &[u8]) -> Result<serde_json::Value, ApiError> {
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
    Ok(serde_json::json!({"hash":hash,"bytes":bytes.len()}))
}
pub(crate) fn blob(c: &Connection, hash: &str) -> Result<Vec<u8>, ApiError> {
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
