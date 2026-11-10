use super::{Kind, Snapshot};
use crate::core::http::ApiError;
use rusqlite::{Connection, OptionalExtension, Row, Transaction};
impl Snapshot {
    pub(crate) fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let kind = match row.get::<_, String>(1)?.as_str() {
            "header" => Kind::Header,
            "item" => Kind::Item,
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
pub(super) fn load(c: &Connection, id: &str) -> Result<Option<Snapshot>, ApiError> {
    Ok(c.query_row(
        "SELECT id,kind,version,deleted,data FROM vault_objects WHERE id=?1",
        [id],
        Snapshot::from_row,
    )
    .optional()?)
}
pub(super) fn sequence(c: &Connection) -> Result<i64, ApiError> {
    Ok(c.query_row(
        "SELECT coalesce(max(sequence),0) FROM sync_changes",
        [],
        |r| r.get(0),
    )?)
}
pub(super) fn store(
    tx: &Transaction<'_>,
    device_id: &str,
    snapshot: &Snapshot,
) -> Result<i64, ApiError> {
    let data = snapshot
        .data
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|_| ApiError::internal())?;
    let kind = match snapshot.kind {
        Kind::Header => "header",
        Kind::Item => "item",
    };
    tx.execute("INSERT INTO vault_objects(id,kind,version,deleted,data) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(id) DO UPDATE SET kind=excluded.kind,version=excluded.version,deleted=excluded.deleted,data=excluded.data",(&snapshot.id,kind,snapshot.version,snapshot.deleted,data))?;
    let encoded = serde_json::to_string(snapshot).map_err(|_| ApiError::internal())?;
    tx.execute("INSERT INTO sync_changes(entity_type,vault_id,version,deleted,vault_data,device_id) VALUES('vault',?1,?2,?3,?4,?5)",(&snapshot.id,snapshot.version,snapshot.deleted,encoded,device_id))?;
    Ok(tx.last_insert_rowid())
}
