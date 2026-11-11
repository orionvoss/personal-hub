use super::local;
use crate::core::{http::ApiError, storage::Database};
use crate::modules::mail::{
    effects, ingestion,
    model::*,
    providers::{self, ProviderError, cloud::Cloud, graph::Graph},
    storage,
};
use rusqlite::OptionalExtension;
use serde_json::json;
use std::{collections::BTreeSet, sync::Arc};

pub(super) async fn graph_sync(
    db: Arc<Database>,
    op: &OperationData,
    graph: &Graph,
    token: &str,
) -> providers::Result<()> {
    let mut access = token.to_owned();
    let folders = match graph.folders(&access).await {
        Err(e) if e.code == "mail_authorization_required" => {
            access = super::auth::access_token(db.clone(), op, true).await?;
            graph.folders(&access).await?
        }
        result => result?,
    };
    let observed = folders
        .iter()
        .map(|f| f.id.clone())
        .collect::<BTreeSet<_>>();
    mark_missing_folders(db.clone(), op, observed)
        .await
        .map_err(local)?;
    for folder in folders {
        let folder_id = folder.id.clone();
        ingestion::folder(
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
        for metadata in delta.messages {
            match graph_message(db.clone(), op, graph, &mut access, &metadata.id).await {
                Ok(remote) => {
                    ingestion::message(
                        db.clone(),
                        op.actor_id.clone(),
                        op.account_id.clone(),
                        remote,
                    )
                    .await
                    .map_err(local)?;
                }
                Err(e) => {
                    ingestion::incomplete(
                        db.clone(),
                        op.actor_id.clone(),
                        op.account_id.clone(),
                        metadata,
                        e.code,
                    )
                    .await
                    .map_err(local)?;
                    return Err(e);
                }
            }
        }
        // Delta removals may be moves. Resolve immutable identity before marking absent.
        for remote_id in delta.removed {
            match graph_message(db.clone(), op, graph, &mut access, &remote_id).await {
                Ok(remote) => {
                    ingestion::message(
                        db.clone(),
                        op.actor_id.clone(),
                        op.account_id.clone(),
                        remote,
                    )
                    .await
                    .map_err(local)?;
                }
                Err(e) if e.code == "mail_remote_not_found" => {
                    ingestion::missing(
                        db.clone(),
                        op.actor_id.clone(),
                        op.account_id.clone(),
                        remote_id,
                    )
                    .await
                    .map_err(local)?;
                }
                Err(e) => return Err(e),
            }
        }
        let account = op.account_id.clone();
        let value = json!({"format":1,"folder_id":folder_id,"delta_link":delta.cursor}).to_string();
        storage::internal(db.clone(), move |tx| {
            tx.execute("INSERT INTO mail_cursors(account_id,scope,cursor_json) VALUES(?1,?2,?3) ON CONFLICT(account_id,scope) DO UPDATE SET cursor_json=excluded.cursor_json", (account, scope, value))?;
            Ok(())
        }).await.map_err(local)?;
    }
    confirm_observed(db, op).await.map_err(local)
}
async fn graph_message(
    db: Arc<Database>,
    op: &OperationData,
    graph: &Graph,
    access: &mut String,
    id: &str,
) -> providers::Result<providers::RemoteMessage> {
    match graph.message(access, id).await {
        Err(e) if e.code == "mail_authorization_required" => {
            *access = super::auth::access_token(db, op, true).await?;
            graph.message(access, id).await
        }
        result => result,
    }
}
async fn graph_delta(
    db: Arc<Database>,
    op: &OperationData,
    graph: &Graph,
    access: &mut String,
    folder: &str,
    cursor: Option<&str>,
) -> providers::Result<providers::Delta> {
    match graph.delta(access, folder, cursor).await {
        Err(e) if e.code == "mail_authorization_required" => {
            *access = super::auth::access_token(db, op, true).await?;
            graph.delta(access, folder, cursor).await
        }
        result => result,
    }
}

pub(super) async fn cloud_sync(
    db: Arc<Database>,
    op: &OperationData,
    a: &AccountData,
    cloud: &Cloud,
    token: &str,
) -> providers::Result<()> {
    let mailbox = cloud
        .sync(
            token,
            a.remote_id
                .as_deref()
                .ok_or_else(|| ProviderError::new("mail_account_not_ready"))?,
        )
        .await?;
    let mut seen = BTreeSet::new();
    for f in mailbox.folders {
        ingestion::folder(db.clone(), op.actor_id.clone(), op.account_id.clone(), f)
            .await
            .map_err(local)?;
    }
    for metadata in mailbox.messages {
        seen.insert(metadata.id.clone());
        match cloud.hydrate(token, &metadata).await {
            Ok(remote) => {
                ingestion::message(
                    db.clone(),
                    op.actor_id.clone(),
                    op.account_id.clone(),
                    remote,
                )
                .await
                .map_err(local)?;
            }
            Err(e) => {
                ingestion::incomplete(
                    db.clone(),
                    op.actor_id.clone(),
                    op.account_id.clone(),
                    metadata,
                    e.code,
                )
                .await
                .map_err(local)?;
                return Err(e);
            }
        }
    }
    let account = op.account_id.clone();
    let missing = storage::internal(db.clone(), move |tx| {
        let mut s = tx.prepare(
            "SELECT remote_id FROM mail_remote_ids WHERE account_id=?1 AND kind='message'",
        )?;
        Ok(s.query_map([account], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .filter(|id| !seen.contains(id))
            .collect::<Vec<_>>())
    })
    .await
    .map_err(local)?;
    for remote in missing {
        ingestion::missing(
            db.clone(),
            op.actor_id.clone(),
            op.account_id.clone(),
            remote,
        )
        .await
        .map_err(local)?;
    }
    confirm_observed(db, op).await.map_err(local)
}
pub(super) async fn mark_missing_folders(
    db: Arc<Database>,
    op: &OperationData,
    observed: BTreeSet<String>,
) -> Result<(), ApiError> {
    let account = op.account_id.clone();
    let actor = op.actor_id.clone();
    storage::internal(db, move |tx| {
        let mut stmt = tx.prepare("SELECT id,kind,version,deleted,data FROM mail_objects WHERE kind='folder' AND json_extract(data,'$.account_id')=?1")?;
        let folders = stmt.query_map([&account], Snapshot::from_row)?.collect::<Result<Vec<_>, _>>()?;
        drop(stmt);
        for mut s in folders {
            let Some(Data::Folder(d)) = &mut s.data else { continue; };
            if !observed.contains(&d.remote_id) && !d.remote_missing {
                d.remote_missing = true;
                s.version = s.version.checked_add(1).ok_or_else(ApiError::internal)?;
                effects::apply_effect(tx, &actor, Effect {
                    id: effects::random_id()?,
                    account_id: account.clone(),
                    operation_id: None,
                    kind: "source".into(),
                    updates: vec![s]
                })?;
            }
        }
        Ok(())
    }).await
}
pub(super) async fn confirm_observed(
    db: Arc<Database>,
    op: &OperationData,
) -> Result<(), ApiError> {
    let account = op.account_id.clone();
    storage::internal(db, move |tx| {
        let mut stmt = tx.prepare("SELECT id,kind,version,deleted,data FROM mail_objects WHERE kind='operation' AND json_extract(data,'$.account_id')=?1 AND json_extract(data,'$.state') IN ('accepted','unknown')")?;
        let rows = stmt.query_map([&account], Snapshot::from_row)?.collect::<Result<Vec<_>, _>>()?;
        drop(stmt);
        for mut s in rows {
            let Some(Data::Operation(d)) = &mut s.data else { continue; };
            if !matches!(d.action, Action::Send { .. }) { continue; }
            let mut ids = d.remote_ids.clone();
            ids.extend(d.remote_draft_id.iter().cloned());
            let confirmed = ids.iter().any(|id| matches!(
                storage::load(tx, &storage::source_id("message", &account, id)),
                Ok(Some(Snapshot { data: Some(Data::Message(m)), .. }))
                if !m.is_draft && !m.remote_missing && m.sent_at.is_some()
            ));
            if confirmed {
                d.state = OperationState::Confirmed;
                d.phase = "done".into();
                d.error = None;
                let actor = d.actor_id.clone();
                s.version = s.version.checked_add(1).ok_or_else(ApiError::internal)?;
                effects::apply_effect(tx, &actor, Effect {
                    id: effects::random_id()?,
                    account_id: account.clone(),
                    operation_id: Some(s.id.clone()),
                    kind: "source".into(),
                    updates: vec![s]
                })?;
            }
        }
        Ok(())
    }).await
}
