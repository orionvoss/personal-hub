use super::*;
use crate::core::http::ApiError;
use rusqlite::{Connection, OptionalExtension, Row, Transaction};
use sha2::{Digest, Sha256};
pub(crate) async fn internal<T, F>(
    db: std::sync::Arc<crate::core::storage::Database>,
    work: F,
) -> Result<T, ApiError>
where
    T: Send + 'static,
    F: FnOnce(&Transaction<'_>) -> Result<T, ApiError> + Send + 'static,
{
    db.call("mail internal transaction", move |c| {
        let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        match work(&tx) {
            Ok(v) => {
                tx.commit()?;
                Ok(Ok(v))
            }
            Err(e) => Ok(Err(e)),
        }
    })
    .await
    .map_err(|_| ApiError::internal())?
}
impl Snapshot {
    pub(crate) fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let kind: Kind = serde_json::from_value(serde_json::Value::String(row.get(1)?))
            .map_err(|_| rusqlite::Error::InvalidQuery)?;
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
        "SELECT id,kind,version,deleted,data FROM mail_objects WHERE id=?1",
        [id],
        Snapshot::from_row,
    )
    .optional()?)
}
pub(crate) fn high(c: &Connection) -> Result<i64, ApiError> {
    Ok(c.query_row(
        "SELECT coalesce(max(sequence),0) FROM object_changes",
        [],
        |r| r.get(0),
    )?)
}
pub(crate) fn store(tx: &Transaction<'_>, actor: &str, s: &Snapshot) -> Result<i64, ApiError> {
    let kind = serde_json::to_value(s.kind).map_err(|_| ApiError::internal())?;
    let data = s
        .data
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|_| ApiError::internal())?;
    tx.execute("INSERT INTO mail_objects(id,kind,version,deleted,data) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(id) DO UPDATE SET kind=excluded.kind,version=excluded.version,deleted=excluded.deleted,data=excluded.data",(&s.id,kind.as_str(),s.version,s.deleted,data))?;
    tx.execute("INSERT INTO object_changes(entity_type,mail_id,version,deleted,mail_data,receipt_namespace) VALUES('mail',?1,?2,?3,?4,?5)",(&s.id,s.version,s.deleted,serde_json::to_string(s).map_err(|_|ApiError::internal())?,actor))?;
    let sequence = tx.last_insert_rowid();
    match &s.data {
        Some(Data::Folder(d)) => {
            tx.execute("INSERT INTO mail_remote_ids(account_id,kind,remote_id,object_id) VALUES(?1,'folder',?2,?3) ON CONFLICT(account_id,kind,remote_id) DO NOTHING",(&d.account_id,&d.remote_id,&s.id))?;
        }
        Some(Data::Message(d)) => {
            tx.execute("INSERT INTO mail_remote_ids(account_id,kind,remote_id,object_id) VALUES(?1,'message',?2,?3) ON CONFLICT(account_id,kind,remote_id) DO NOTHING",(&d.account_id,&d.remote_id,&s.id))?;
            let body = d
                .body
                .as_ref()
                .map(|r| blob(tx, &r.hash))
                .transpose()?
                .unwrap_or_default();
            let body: serde_json::Value =
                serde_json::from_slice(&body).unwrap_or(serde_json::Value::Null);
            let search = search_text(d, &body);
            tx.execute("INSERT INTO mail_message_search(object_id,text) VALUES(?1,?2) ON CONFLICT(object_id) DO UPDATE SET text=excluded.text",(&s.id,search))?;
        }
        _ => {}
    }
    Ok(sequence)
}
pub(crate) fn search_text(d: &MessageData, body: &serde_json::Value) -> String {
    let mut fields = vec![d.subject.as_str(), body["text"].as_str().unwrap_or("")];
    for a in d
        .from
        .iter()
        .chain(&d.to)
        .chain(&d.cc)
        .chain(&d.bcc)
        .chain(&d.reply_to)
    {
        fields.extend([a.name.as_str(), a.address.as_str()]);
    }
    fields.extend(d.local.tags.iter().map(String::as_str));
    fields.join("\n").to_ascii_lowercase()
}
pub(crate) fn blob(c: &Connection, hash: &str) -> Result<Vec<u8>, ApiError> {
    c.query_row("SELECT bytes FROM mail_blobs WHERE hash=?1", [hash], |r| {
        r.get(0)
    })
    .optional()?
    .ok_or_else(|| ApiError::not_found("mail_blob_not_found"))
}
pub(crate) fn put_blob(tx: &Transaction<'_>, bytes: &[u8]) -> Result<BlobRef, ApiError> {
    if bytes.len() > 32 * 1024 * 1024 {
        return Err(ApiError::bad_request("mail_blob_limit"));
    }
    let hash = hash_bytes(bytes);
    tx.execute("INSERT INTO mail_blobs(hash,byte_length,bytes) VALUES(?1,?2,?3) ON CONFLICT(hash) DO NOTHING",(&hash,bytes.len() as i64,bytes))?;
    let stored: i64 = tx.query_row(
        "SELECT byte_length FROM mail_blobs WHERE hash=?1",
        [&hash],
        |r| r.get(0),
    )?;
    if stored != bytes.len() as i64 {
        return Err(ApiError::internal());
    }
    Ok(BlobRef {
        hash,
        bytes: bytes.len() as u64,
    })
}
pub(crate) fn source_id(kind: &str, account: &str, remote: &str) -> String {
    hash_bytes(format!("personal-hub-mail-v1\0{kind}\0{account}\0{remote}").as_bytes())
}
pub(crate) fn hash_bytes(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
