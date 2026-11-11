use super::model::*;
use crate::core::http::ApiError;
use rusqlite::{Connection, OptionalExtension, Row, Transaction};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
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
        "SELECT coalesce(max(sequence),0) FROM sync_changes",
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
    tx.execute("INSERT INTO sync_changes(entity_type,mail_id,version,deleted,mail_data,device_id) VALUES('mail',?1,?2,?3,?4,?5)",(&s.id,s.version,s.deleted,serde_json::to_string(s).map_err(|_|ApiError::internal())?,actor))?;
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
        Some(Data::Operation(op))
            if matches!(
                op.state,
                OperationState::Accepted | OperationState::Confirmed
            ) =>
        {
            if let Action::Send { draft_id, .. } = &op.action {
                tx.execute(
                    "DELETE FROM mail_draft_links WHERE draft_id=?1 AND remote_id=?2",
                    (draft_id, &op.remote_draft_id),
                )?;
            }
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
pub(crate) fn context(
    c: &Connection,
    request: &Mutation,
    current: Option<&Snapshot>,
    actor: &str,
) -> Result<Context, ApiError> {
    let mut ctx = Context {
        actor_id: actor.into(),
        ..Context::default()
    };
    let mut pending = BTreeSet::new();
    if let Some(s) = current {
        ctx.objects.insert(s.id.clone(), s.clone());
    }
    match &request.operation {
        Operation::CreateDraft { data } | Operation::ReplaceDraft { data } => {
            pending.insert(data.account_id.clone());
            pending.extend(data.source_message_id.iter().cloned());
        }
        Operation::Queue { account_id, action } => {
            pending.insert(account_id.clone());
            match action {
                Action::Send {
                    draft_id, retry_of, ..
                } => {
                    pending.insert(draft_id.clone());
                    pending.extend(retry_of.iter().cloned());
                }
                Action::SaveDraft { draft_id, .. } => {
                    pending.insert(draft_id.clone());
                }
                Action::SetRead { message_id, .. } | Action::Delete { message_id, .. } => {
                    pending.insert(message_id.clone());
                }
                Action::Move {
                    message_id,
                    folder_id,
                    ..
                } => {
                    pending.insert(message_id.clone());
                    pending.insert(folder_id.clone());
                }
                Action::Sync {} => {}
            }
        }
        _ => {}
    }
    loop {
        for s in ctx.objects.values() {
            if let Some(id) = s.account_id() {
                pending.insert(id.into());
            }
            if let Some(Data::Draft(d)) = &s.data {
                pending.extend(d.source_message_id.iter().cloned());
            }
            if let Some(Data::Operation(op)) = &s.data
                && let Some(d) = &op.frozen_draft
            {
                pending.extend(d.source_message_id.iter().cloned());
            }
        }
        let missing: Vec<_> = pending
            .iter()
            .filter(|id| !ctx.objects.contains_key(*id))
            .cloned()
            .collect();
        if missing.is_empty() {
            break;
        }
        let mut added = false;
        for id in missing {
            if let Some(s) = load(c, &id)? {
                ctx.objects.insert(id, s);
                added = true;
            }
        }
        if !added {
            break;
        }
    }
    let mut refs: Vec<_> = ctx.objects.values().flat_map(Snapshot::blob_refs).collect();
    if let Operation::CreateDraft { data } | Operation::ReplaceDraft { data } = &request.operation {
        refs.extend(data.attachments.iter().map(|a| BlobRef {
            hash: a.hash.clone(),
            bytes: a.bytes,
        }));
    }
    for r in refs {
        if let Some(length) = c
            .query_row(
                "SELECT byte_length FROM mail_blobs WHERE hash=?1",
                [&r.hash],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
        {
            ctx.blobs.insert(
                r.hash,
                u64::try_from(length).map_err(|_| ApiError::internal())?,
            );
        }
    }
    if let Operation::Queue {
        action:
            Action::Send {
                draft_id,
                draft_version,
                retry_of,
                ..
            },
        ..
    } = &request.operation
    {
        ctx.send_claimed=c.query_row("SELECT EXISTS(SELECT 1 FROM mail_send_claims WHERE draft_id=?1 AND draft_version=?2 AND attempt_key=?3)",(draft_id,draft_version,retry_of.as_deref().unwrap_or("initial")),|r|r.get(0))?;
    }
    Ok(ctx)
}
