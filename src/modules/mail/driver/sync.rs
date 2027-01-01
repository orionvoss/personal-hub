use super::{Cursors, SyncJob, access_token, is_fatal, local, save_cursor};
use crate::core::{http::ApiError, storage::Database};
use crate::modules::mail::{
    providers::{self, ProviderError, graph::Graph},
    *,
};
use rusqlite::OptionalExtension;
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub(super) async fn graph_sync(
    db: Arc<Database>,
    op: &SyncJob,
    graph: &Graph,
    token: &str,
) -> providers::Result<Cursors> {
    let mut access = token.to_owned();
    let folders = match graph.folders(&access).await {
        Err(e) if e.code == "mail_authorization_required" => {
            access = access_token(db.clone(), op, true).await?;
            graph.folders(&access).await?
        }
        result => result?,
    };
    let observed = folders
        .iter()
        .map(|f| f.id.clone())
        .collect::<BTreeSet<_>>();
    let mut known = mark_missing_folders(db.clone(), op, observed)
        .await
        .map_err(local)?;
    for name in providers::graph::SYSTEM_FOLDERS {
        if known.values().any(|v| v == name) {
            continue;
        }
        let id = match graph.system_folder_id(&access, name).await {
            Err(e) if e.code == "mail_authorization_required" => {
                access = access_token(db.clone(), op, true).await?;
                graph.system_folder_id(&access, name).await?
            }
            result => result?,
        };
        if let Some(id) = id {
            known.insert(id, name.to_owned());
        }
    }
    let mut first_error: Option<ProviderError> = None;
    for mut folder in folders {
        folder.well_known_name = known.remove(&folder.id);
        let folder_id = folder.id.clone();
        effects::folder(
            db.clone(),
            op.actor_id.clone(),
            op.account_id.clone(),
            folder,
        )
        .await
        .map_err(local)?;
        let account = op.account_id.clone();
        let scope = format!("folder:{folder_id}");
        let scope_read = scope.clone();
        let cursor = storage::internal(db.clone(), move |tx| {
            Ok(tx
                .query_row(
                    "SELECT cursor_json FROM mail_cursors WHERE account_id=?1 AND scope=?2",
                    (account, scope_read),
                    |r| r.get::<_, String>(0),
                )
                .optional()?)
        })
        .await
        .map_err(local)?;
        let cursor = cursor
            .map(|s| serde_json::from_str::<serde_json::Value>(&s))
            .transpose()
            .map_err(|_| ProviderError::new("mail_invalid_cursor"))?;
        let (mut delta, reset) = match graph_delta(
            db.clone(),
            op,
            graph,
            &mut access,
            &folder_id,
            cursor.as_ref().and_then(|v| v["delta_link"].as_str()),
        )
        .await
        {
            Ok(delta) => (delta, false),
            Err(e) if e.code == "mail_delta_expired" => (
                graph_delta(db.clone(), op, graph, &mut access, &folder_id, None).await?,
                true,
            ),
            Err(e) => return Err(e),
        };
        if reset {
            let folder = storage::source_id("folder", &op.account_id, &folder_id);
            let account = op.account_id.clone();
            let observed = delta
                .messages
                .iter()
                .map(|m| m.id.clone())
                .collect::<BTreeSet<_>>();
            let absent = storage::internal(db.clone(), move |tx| {
                let mut stmt = tx.prepare("SELECT json_extract(data,'$.remote_id') FROM mail_objects WHERE kind='message' AND json_extract(data,'$.account_id')=?1 AND EXISTS(SELECT 1 FROM json_each(data,'$.folder_ids') WHERE value=?2)")?;
                Ok(stmt.query_map((account, folder), |r| r.get::<_, String>(0))?
                    .collect::<Result<Vec<_>, _>>()?
                    .into_iter()
                    .filter(|id| !observed.contains(id))
                    .collect::<Vec<_>>())
            }).await.map_err(local)?;
            delta.removed.extend(absent);
            delta.removed.sort();
            delta.removed.dedup();
        }
        let mut folder_failed = false;
        for metadata in delta.messages {
            match graph_message(db.clone(), op, graph, &mut access, &metadata.id).await {
                Ok(remote) => {
                    super::store_message(db.clone(), op, remote).await?;
                }
                Err(e) if e.code == "mail_remote_not_found" => {
                    effects::missing(
                        db.clone(),
                        op.actor_id.clone(),
                        op.account_id.clone(),
                        metadata.id,
                    )
                    .await
                    .map_err(local)?;
                }
                Err(e) => {
                    effects::incomplete(
                        db.clone(),
                        op.actor_id.clone(),
                        op.account_id.clone(),
                        metadata,
                        e.code,
                    )
                    .await
                    .map_err(local)?;
                    if super::is_poison(&e) {
                        continue;
                    }
                    if is_fatal(&e) {
                        return Err(e);
                    }
                    folder_failed = true;
                    first_error.get_or_insert(e);
                }
            }
        }
        // Delta removals may be moves. Resolve immutable identity before marking absent.
        for remote_id in delta.removed {
            match graph_message(db.clone(), op, graph, &mut access, &remote_id).await {
                Ok(remote) => {
                    super::store_message(db.clone(), op, remote).await?;
                }
                Err(e) if e.code == "mail_remote_not_found" => {
                    effects::missing(
                        db.clone(),
                        op.actor_id.clone(),
                        op.account_id.clone(),
                        remote_id,
                    )
                    .await
                    .map_err(local)?;
                }
                Err(e) if super::is_poison(&e) => continue,
                Err(e) if is_fatal(&e) => return Err(e),
                Err(e) => {
                    folder_failed = true;
                    first_error.get_or_insert(e);
                }
            }
        }
        if !folder_failed {
            let value =
                json!({"format":1,"folder_id":folder_id,"delta_link":delta.cursor}).to_string();
            save_cursor(db.clone(), op.account_id.clone(), scope, value).await?;
        }
    }
    if let Some(error) = first_error {
        return Err(error);
    }
    Ok(vec![])
}

async fn graph_message(
    db: Arc<Database>,
    op: &SyncJob,
    graph: &Graph,
    access: &mut String,
    id: &str,
) -> providers::Result<providers::RemoteMessage> {
    match graph.message(access, id).await {
        Err(e) if e.code == "mail_authorization_required" => {
            *access = access_token(db, op, true).await?;
            graph.message(access, id).await
        }
        result => result,
    }
}
async fn graph_delta(
    db: Arc<Database>,
    op: &SyncJob,
    graph: &Graph,
    access: &mut String,
    folder: &str,
    cursor: Option<&str>,
) -> providers::Result<providers::Delta> {
    match graph.delta(access, folder, cursor).await {
        Err(e) if e.code == "mail_authorization_required" => {
            *access = access_token(db, op, true).await?;
            graph.delta(access, folder, cursor).await
        }
        result => result,
    }
}

pub(super) async fn mark_missing_folders(
    db: Arc<Database>,
    op: &SyncJob,
    observed: BTreeSet<String>,
) -> Result<BTreeMap<String, String>, ApiError> {
    let account = op.account_id.clone();
    let actor = op.actor_id.clone();
    storage::internal(db, move |tx| {
        let mut stmt = tx.prepare("SELECT id,kind,version,deleted,data FROM mail_objects WHERE kind='folder' AND json_extract(data,'$.account_id')=?1")?;
        let folders = stmt.query_map([&account], Snapshot::from_row)?.collect::<Result<Vec<_>, _>>()?;
        drop(stmt);
        let mut known = BTreeMap::new();
        for mut s in folders {
            let Some(Data::Folder(d)) = &mut s.data else { continue; };
            if observed.contains(&d.remote_id) {
                if let Some(name) = &d.well_known_name {
                    known.insert(d.remote_id.clone(), name.clone());
                }
            } else if !d.remote_missing {
                d.remote_missing = true;
                s.version = s.version.checked_add(1).ok_or_else(ApiError::internal)?;
                effects::apply_effect(tx, &actor, Effect {
                    id: effects::random_id()?,
                    account_id: account.clone(),
                    kind: "source".into(),
                    updates: vec![s]
                })?;
            }
        }
        Ok(known)
    }).await
}
