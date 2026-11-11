use super::{
    drafts, local,
    state::update,
    sync::{confirm_observed, mark_missing_folders},
};
use crate::core::{http::ApiError, storage::Database};
use crate::modules::mail::{
    ingestion,
    model::*,
    providers::{self, ProviderError, gmail::Gmail},
    storage,
};
use rusqlite::OptionalExtension;
use serde_json::{Value, json};
use std::{collections::BTreeSet, sync::Arc};

pub(super) async fn sync(
    db: Arc<Database>,
    op: &OperationData,
    gmail: &Gmail,
    token: &str,
) -> providers::Result<()> {
    let mut access = token.to_owned();
    let folders = match gmail.folders(&access).await {
        Err(e) if e.code == "mail_authorization_required" => {
            access = super::auth::access_token(db.clone(), op, true).await?;
            gmail.folders(&access).await?
        }
        result => result?,
    };
    mark_missing_folders(
        db.clone(),
        op,
        folders.iter().map(|f| f.id.clone()).collect(),
    )
    .await
    .map_err(local)?;
    for folder in folders {
        ingestion::folder(
            db.clone(),
            op.actor_id.clone(),
            op.account_id.clone(),
            folder,
        )
        .await
        .map_err(local)?;
    }
    let account = op.account_id.clone();
    let cursor = storage::internal(db.clone(), move |tx| {
        Ok(tx
            .query_row(
                "SELECT cursor_json FROM mail_cursors WHERE account_id=?1 AND scope='gmail'",
                [account],
                |r| r.get::<_, String>(0),
            )
            .optional()?)
    })
    .await
    .map_err(local)?;
    let cursor = cursor
        .map(|value| serde_json::from_str::<Value>(&value))
        .transpose()
        .map_err(|_| ProviderError::new("mail_invalid_cursor"))?;
    let cursor_value = cursor.as_ref().and_then(|v| v["history_id"].as_str());
    let changes = match gmail.changes(&access, cursor_value).await {
        Err(e) if e.code == "mail_authorization_required" => {
            access = super::auth::access_token(db.clone(), op, true).await?;
            gmail.changes(&access, cursor_value).await?
        }
        result => result?,
    };
    let seen = changes.ids.clone();
    for id in changes.ids {
        match read_message(db.clone(), op, gmail, &mut access, &id).await {
            Ok(message) => {
                ingestion::message(
                    db.clone(),
                    op.actor_id.clone(),
                    op.account_id.clone(),
                    message,
                )
                .await
                .map_err(local)?;
            }
            Err(e) if e.code == "mail_remote_not_found" => {
                ingestion::missing(db.clone(), op.actor_id.clone(), op.account_id.clone(), id)
                    .await
                    .map_err(local)?;
            }
            Err(e) => return Err(e),
        }
    }
    if changes.full {
        let account = op.account_id.clone();
        let missing = storage::internal(db.clone(), move |tx| {
            let mut statement = tx.prepare(
                "SELECT remote_id FROM mail_remote_ids WHERE account_id=?1 AND kind='message'",
            )?;
            Ok(statement
                .query_map([account], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?
                .into_iter()
                .filter(|id| !seen.contains(id))
                .collect::<Vec<_>>())
        })
        .await
        .map_err(local)?;
        for id in missing {
            // A full list isn't an atomic snapshot. Resolve identity before marking absent.
            match read_message(db.clone(), op, gmail, &mut access, &id).await {
                Ok(message) => {
                    ingestion::message(
                        db.clone(),
                        op.actor_id.clone(),
                        op.account_id.clone(),
                        message,
                    )
                    .await
                    .map_err(local)?;
                }
                Err(e) if e.code == "mail_remote_not_found" => {
                    ingestion::missing(db.clone(), op.actor_id.clone(), op.account_id.clone(), id)
                        .await
                        .map_err(local)?;
                }
                Err(e) => return Err(e),
            }
        }
    }
    let account = op.account_id.clone();
    let cursor = json!({"format":1,"history_id":changes.cursor}).to_string();
    storage::internal(db.clone(),move|tx|{
        tx.execute("INSERT INTO mail_cursors(account_id,scope,cursor_json) VALUES(?1,'gmail',?2) ON CONFLICT(account_id,scope) DO UPDATE SET cursor_json=excluded.cursor_json",(account,cursor))?;
        Ok(())
    }).await.map_err(local)?;
    confirm_observed(db, op).await.map_err(local)
}

async fn read_message(
    db: Arc<Database>,
    op: &OperationData,
    gmail: &Gmail,
    access: &mut String,
    id: &str,
) -> providers::Result<providers::RemoteMessage> {
    match gmail.message(access, id).await {
        Err(e) if e.code == "mail_authorization_required" => {
            *access = super::auth::access_token(db, op, true).await?;
            gmail.message(access, id).await
        }
        result => result,
    }
}

pub(super) async fn draft(
    db: Arc<Database>,
    id: &str,
    op: &OperationData,
    account: &AccountData,
    gmail: &Gmail,
    token: &str,
) -> providers::Result<()> {
    let frozen = op
        .frozen_draft
        .as_ref()
        .ok_or_else(|| ProviderError::new("mail_invalid_draft"))?;
    let (draft, source) = drafts::draft(db.clone(), frozen.clone())
        .await
        .map_err(local)?;
    let (draft_id, version) = match &op.action {
        Action::Send {
            draft_id,
            draft_version,
            ..
        }
        | Action::SaveDraft {
            draft_id,
            draft_version,
        } => (draft_id.clone(), *draft_version),
        _ => return Err(ProviderError::new("mail_invalid_action")),
    };
    let key = draft_id.clone();
    let link = storage::internal(db.clone(), move |tx| {
        Ok(tx
            .query_row(
                "SELECT remote_id,remote_revision FROM mail_draft_links WHERE draft_id=?1",
                [key],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)),
            )
            .optional()?)
    })
    .await
    .map_err(local)?;
    let link = if matches!(
        op.action,
        Action::Send {
            retry_of: Some(_),
            ..
        }
    ) {
        None
    } else {
        link
    };
    let remote_id = if let Some((remote, revision)) = link {
        let current = gmail.draft(token, &remote).await?;
        if current.message.remote_revision != revision {
            ingestion::message(
                db.clone(),
                op.actor_id.clone(),
                op.account_id.clone(),
                current.message,
            )
            .await
            .map_err(local)?;
            return Err(ProviderError::new("mail_source_changed"));
        }
        Some(remote)
    } else {
        None
    };
    let from = providers::Address {
        name: account.label.clone(),
        address: account
            .address
            .clone()
            .ok_or_else(|| ProviderError::new("mail_account_not_ready"))?,
    };
    let saved = gmail
        .save_draft(
            token,
            remote_id.as_deref(),
            &from,
            drafts::draft_mode(&frozen.mode, source.as_deref())?,
            &draft,
        )
        .await?;
    update(
        db.clone(),
        id.into(),
        OperationState::InFlight,
        "remote_draft",
        Some(saved.id.clone()),
        None,
        None,
    )
    .await
    .map_err(local)?;
    let revision = saved.message.remote_revision.clone();
    let remote = saved.id.clone();
    ingestion::message(
        db.clone(),
        op.actor_id.clone(),
        op.account_id.clone(),
        saved.message,
    )
    .await
    .map_err(local)?;
    let account = op.account_id.clone();
    storage::internal(db.clone(),move|tx|{
        tx.execute("INSERT INTO mail_draft_links(draft_id,account_id,remote_id,draft_version,remote_revision) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(draft_id) DO UPDATE SET remote_id=excluded.remote_id,draft_version=excluded.draft_version,remote_revision=excluded.remote_revision",(draft_id,account,remote,version,revision))?;
        Ok(())
    }).await.map_err(local)?;
    if matches!(op.action, Action::SaveDraft { .. }) {
        return update(
            db,
            id.into(),
            OperationState::Confirmed,
            "done",
            None,
            None,
            None,
        )
        .await
        .map_err(local);
    }
    update(
        db.clone(),
        id.into(),
        OperationState::InFlight,
        "dispatch",
        None,
        None,
        None,
    )
    .await
    .map_err(local)?;
    let accepted = gmail.send(token, &saved.id).await?;
    update(
        db,
        id.into(),
        OperationState::Accepted,
        "accepted",
        None,
        Some(accepted.remote_ids),
        None,
    )
    .await
    .map_err(local)
}

pub(super) async fn source(
    db: Arc<Database>,
    id: &str,
    op: &OperationData,
    gmail: &Gmail,
    token: &str,
) -> providers::Result<()> {
    let base = op
        .base_message
        .as_ref()
        .ok_or_else(|| ProviderError::new("mail_source_unavailable"))?;
    let current = gmail.message(token, &base.remote_id).await?;
    let folders = current
        .folder_ids
        .iter()
        .map(|folder| storage::source_id("folder", &op.account_id, folder))
        .collect::<BTreeSet<_>>();
    if current.remote_revision != base.remote_revision
        || current.is_read != base.is_read
        || folders != base.folder_ids.iter().cloned().collect()
    {
        ingestion::message(
            db.clone(),
            op.actor_id.clone(),
            op.account_id.clone(),
            current,
        )
        .await
        .map_err(local)?;
        return Err(ProviderError::new("mail_source_changed"));
    }
    update(
        db.clone(),
        id.into(),
        OperationState::InFlight,
        "dispatch",
        None,
        None,
        None,
    )
    .await
    .map_err(local)?;
    match &op.action {
        Action::SetRead { is_read, .. } => gmail.set_read(token, &base.remote_id, *is_read).await?,
        Action::Move { folder_id, .. } => {
            let key = folder_id.clone();
            let account = op.account_id.clone();
            let remote = storage::internal(db.clone(), move |tx| {
                match storage::load(tx, &key)?.and_then(|s| s.data) {
                    Some(Data::Folder(folder))
                        if folder.account_id == account && !folder.remote_missing =>
                    {
                        Ok(folder.remote_id)
                    }
                    _ => Err(ApiError::bad_request("mail_folder_not_found")),
                }
            })
            .await
            .map_err(local)?;
            gmail.move_message(token, &base.remote_id, &remote).await?;
        }
        Action::Delete { .. } => gmail.trash(token, &base.remote_id).await?,
        _ => return Err(ProviderError::new("mail_invalid_action")),
    }
    let observed = gmail
        .message(token, &base.remote_id)
        .await
        .map_err(ProviderError::uncertain)?;
    ingestion::message(
        db.clone(),
        op.actor_id.clone(),
        op.account_id.clone(),
        observed,
    )
    .await
    .map_err(local)?;
    update(
        db,
        id.into(),
        OperationState::Confirmed,
        "done",
        None,
        None,
        None,
    )
    .await
    .map_err(local)
}
