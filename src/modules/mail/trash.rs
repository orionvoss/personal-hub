//! Local-only transitions. A whole selection, including its receipt, commits once.
mod purge;

use super::{Data, Kind, Provider, Snapshot, commands, effects, oauth, storage};
use crate::core::{
    http::{ApiError, Reply},
    identity::valid_id,
    storage::Database,
};
use rusqlite::Transaction;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{collections::BTreeSet, sync::Arc, time::Duration};

const RETENTION: i64 = 30 * 86400;
pub(super) type Selection = Vec<(String, i64)>;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    pub request_id: String,
    pub batch: Action,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Action {
    Archive {
        items: Selection,
    },
    Unarchive {
        items: Selection,
    },
    Trash {
        items: Selection,
    },
    Restore {
        items: Selection,
    },
    Purge {
        items: Selection,
        confirm: bool,
    },
    Empty {
        account_id: Option<String>,
        through: i64,
        messages: usize,
        confirm: bool,
    },
    DeleteMailbox {
        account_id: String,
        base_version: i64,
        through: i64,
        messages: usize,
        attachments: usize,
        confirm: bool,
    },
}

impl Action {
    pub fn selection(&self) -> Option<&Selection> {
        match self {
            Self::Archive { items }
            | Self::Unarchive { items }
            | Self::Trash { items }
            | Self::Restore { items }
            | Self::Purge { items, .. } => Some(items),
            _ => None,
        }
    }

    pub fn valid(&self) -> bool {
        if let Some(items) = self.selection() {
            let mut seen = BTreeSet::new();
            return !matches!(self, Self::Purge { confirm: false, .. })
                && !items.is_empty()
                && items
                    .iter()
                    .all(|(id, v)| valid_id(id) && *v > 0 && seen.insert(id));
        }
        match self {
            Self::Empty {
                account_id,
                through,
                messages,
                confirm,
            } => {
                *confirm
                    && *through > 0
                    && *messages > 0
                    && account_id.as_deref().is_none_or(valid_id)
            }
            Self::DeleteMailbox {
                account_id,
                base_version,
                through,
                confirm,
                ..
            } => *confirm && *through > 0 && *base_version > 0 && valid_id(account_id),
            _ => false,
        }
    }

    // Resolve the full scope under the write lock. The UI counts come from its
    // complete synced mail snapshot, never just the current search page.
    fn targets(&self, tx: &Transaction<'_>) -> Result<Option<Selection>, ApiError> {
        if let Some(items) = self.selection() {
            for (id, version) in items {
                let Some(s) = storage::load(tx, id)? else {
                    return Ok(None);
                };
                if s.version != *version
                    || s.deleted
                    || s.kind != Kind::Message
                    || s.trashed() != matches!(self, Self::Restore { .. } | Self::Purge { .. })
                {
                    return Ok(None);
                }
            }
            return Ok(Some(items.clone()));
        }
        let (account, through, messages, mailbox) = match self {
            Self::Empty {
                account_id,
                through,
                messages,
                ..
            } => (account_id.as_deref(), through, messages, None),
            Self::DeleteMailbox {
                account_id,
                base_version,
                through,
                messages,
                attachments,
                ..
            } => {
                let Some(s) = storage::load(tx, account_id)? else {
                    return Ok(None);
                };
                if s.version != *base_version
                    || !matches!(s.data,Some(Data::Account(a)) if matches!(a.provider,Provider::Cloudflare | Provider::Hosted))
                {
                    return Ok(None);
                }
                (
                    Some(account_id.as_str()),
                    through,
                    messages,
                    Some((*base_version, *attachments)),
                )
            }
            _ => unreachable!(),
        };
        let mut stmt = tx.prepare(
            "SELECT o.id,o.version,c.sequence,o.kind,json_array_length(o.data,'$.attachments')
             FROM mail_objects o JOIN object_changes c ON c.mail_id=o.id AND c.version=o.version
             WHERE o.deleted=0 AND (?1 IS NULL OR json_extract(o.data,'$.account_id')=?1)
             AND ((o.kind='message' AND (?2 OR json_extract(o.data,'$.trashed_at') IS NOT NULL))
                  OR (?2 AND o.kind='folder')) ORDER BY o.kind DESC,o.id",
        )?;
        let mut rows = stmt.query((account, mailbox.is_some()))?;
        let mut targets = vec![];
        let (mut count, mut files) = (0, 0);
        while let Some(row) = rows.next()? {
            if row.get::<_, i64>(2)? > *through {
                return Ok(None);
            }
            if row.get::<_, String>(3)? == "message" {
                count += 1;
                files += row.get::<_, u32>(4)? as usize;
            }
            targets.push((row.get(0)?, row.get(1)?));
        }
        if count != *messages {
            return Ok(None);
        }
        if let Some((version, attachments)) = mailbox {
            if files != attachments {
                return Ok(None);
            }
            targets.push((account.unwrap().to_owned(), version));
        }
        Ok(Some(targets))
    }

    pub fn transition(&self, mut s: Snapshot, at: i64) -> Option<Snapshot> {
        s.version = s.version.checked_add(1)?;
        match self {
            Self::Archive { .. } | Self::Unarchive { .. } => {
                let Some(Data::Message(d)) = &mut s.data else {
                    return None;
                };
                if d.trashed_at.is_some() {
                    return None;
                }
                d.local.archived = matches!(self, Self::Archive { .. });
            }
            Self::Trash { .. } | Self::Restore { .. } => {
                let Some(Data::Message(d)) = &mut s.data else {
                    return None;
                };
                let trash = matches!(self, Self::Trash { .. });
                if d.trashed_at.is_some() == trash {
                    return None;
                }
                d.trashed_at = trash.then_some(at);
            }
            _ => {
                s.deleted = true;
                s.data = None;
            }
        }
        Some(s)
    }
}

pub(super) fn execute(tx: &Transaction<'_>, actor: &str, req: Request) -> Result<Reply, ApiError> {
    if !valid_id(&req.request_id) || !req.batch.valid() {
        return Err(ApiError::bad_request("invalid_mail_batch"));
    }
    let canonical = serde_json::to_string(&req).map_err(|_| ApiError::internal())?;
    let key = &req.request_id;
    if let Some(reply) = commands::previous(tx, actor, key, &canonical)? {
        return Ok(reply);
    }
    let reference = storage::high(tx)?;
    let Some(targets) = req.batch.targets(tx)? else {
        return commands::record(
            tx,
            actor,
            key,
            canonical,
            reference,
            Reply::conflict(json!({"error":"mail_selection_changed"})),
        );
    };
    let at = oauth::now();
    let mut sequence = reference;
    let permanent = matches!(
        req.batch,
        Action::Purge { .. } | Action::Empty { .. } | Action::DeleteMailbox { .. }
    );
    if permanent {
        purge::prepare(tx, &targets)?;
    }
    for (id, _) in &targets {
        let s = storage::load(tx, id)?.ok_or_else(ApiError::internal)?;
        let next = req
            .batch
            .transition(s, at)
            .ok_or_else(|| ApiError::conflict("version_exhausted"))?;
        sequence = storage::store_metadata(tx, actor, &next)?;
    }
    if permanent {
        purge::finish(tx)?;
    }
    let reply =
        Reply::ok(json!({"request_id":key,"sequence":sequence,"affected":targets.len(),"at":at}));
    commands::record(tx, actor, key, canonical, reference, reply)
}

fn expire(tx: &Transaction<'_>, now: i64) -> Result<(), ApiError> {
    let items = tx
        .prepare(
            "SELECT id,version FROM mail_objects
        WHERE kind='message' AND deleted=0 AND json_extract(data,'$.trashed_at')<=?1",
        )?
        .query_map([now - RETENTION], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<Selection, _>>()?;
    if !items.is_empty() {
        tx.execute(
            "INSERT OR IGNORE INTO receipt_namespaces VALUES('mail-expiry')",
            [],
        )?;
        execute(
            tx,
            "mail-expiry",
            Request {
                request_id: effects::random_id()?,
                batch: Action::Purge {
                    items,
                    confirm: true,
                },
            },
        )?;
    }
    Ok(())
}

pub(crate) async fn maintain(db: Arc<Database>) {
    let mut timer = tokio::time::interval(Duration::from_secs(3600));
    loop {
        timer.tick().await;
        if let Err(e) = storage::internal(db.clone(), |tx| expire(tx, oauth::now())).await {
            tracing::error!(component = "mail", code = e.code, "trash cleanup failed");
        }
    }
}

#[test]
fn mail_expiry_uses_the_last_trash_time() {
    let mut c = rusqlite::Connection::open_in_memory().unwrap();
    crate::core::storage::upgrade(&mut c).unwrap();
    let tx = c.transaction().unwrap();
    let m = json!({"account_id":"box","remote_id":"a","folder_ids":[],"subject":"old",
        "to":[],"cc":[],"reply_to":[],"is_read":false,"is_draft":false,"remote_missing":false,
        "attachments":[],"content_complete":false,"local":{"read":false,"archived":false,"tags":[],"links":[]},"trashed_at":100});
    tx.execute(
        "INSERT INTO mail_objects VALUES('msg','message',2,0,?1)",
        [m.to_string()],
    )
    .unwrap();
    expire(&tx, RETENTION + 99).ok().unwrap();
    assert!(!storage::load(&tx, "msg").ok().unwrap().unwrap().deleted);
    expire(&tx, RETENTION + 100).ok().unwrap();
    assert!(storage::load(&tx, "msg").ok().unwrap().unwrap().deleted);
}
