use super::{access_token, local, sync::mark_missing_folders};
use crate::core::storage::Database;
use crate::modules::mail::{
    providers::{self, ProviderError, gmail::Gmail},
    *,
};
use rusqlite::OptionalExtension;
use serde_json::{Value, json};
use std::sync::Arc;

pub(super) async fn sync(
    db: Arc<Database>,
    op: &OperationData,
    gmail: &Gmail,
    token: &str,
) -> providers::Result<()> {
    let mut access = token.to_owned();
    let folders = match gmail.folders(&access).await {
        Err(e) if e.code == "mail_authorization_required" => {
            access = access_token(db.clone(), op, true).await?;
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
        effects::folder(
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
            access = access_token(db.clone(), op, true).await?;
            gmail.changes(&access, cursor_value).await?
        }
        result => result?,
    };
    let seen = changes.ids.clone();
    for id in changes.ids {
        match read_message(db.clone(), op, gmail, &mut access, &id).await {
            Ok(message) => {
                effects::message(
                    db.clone(),
                    op.actor_id.clone(),
                    op.account_id.clone(),
                    message,
                )
                .await
                .map_err(local)?;
            }
            Err(e) if e.code == "mail_remote_not_found" => {
                effects::missing(db.clone(), op.actor_id.clone(), op.account_id.clone(), id)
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
                    effects::message(
                        db.clone(),
                        op.actor_id.clone(),
                        op.account_id.clone(),
                        message,
                    )
                    .await
                    .map_err(local)?;
                }
                Err(e) if e.code == "mail_remote_not_found" => {
                    effects::missing(db.clone(), op.actor_id.clone(), op.account_id.clone(), id)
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
    Ok(())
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
            *access = access_token(db, op, true).await?;
            gmail.message(access, id).await
        }
        result => result,
    }
}
