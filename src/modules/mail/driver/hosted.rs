use super::{
    drafts::{draft, draft_mode},
    local,
    state::{account_status, update},
};
use crate::{
    core::{http::ApiError, storage::Database},
    modules::mail::{
        config::Config,
        effects, ingestion,
        model::*,
        providers::{
            self, ProviderError,
            hosted::{Delivery, Hosted},
        },
        storage,
    },
};
use serde_json::Value;
use std::{collections::BTreeSet, sync::Arc};

pub(super) async fn perform(
    db: Arc<Database>,
    id: &str,
    op: &OperationData,
    _account: &AccountData,
    config: &Config,
    secret: &Value,
) -> providers::Result<()> {
    let hosted = Hosted::new(config)?;
    let token = secret["token"]
        .as_str()
        .ok_or_else(|| ProviderError::new("mail_invalid_credentials"))?;
    match &op.action {
        Action::Sync {} => {
            synchronize(db.clone(), op, &hosted, token).await?;
            observe_delivery(db.clone(), op, &hosted).await?;
            account_status(db.clone(), op, None).await.map_err(local)?;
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
        Action::Send { .. } => {
            let data = op
                .frozen_draft
                .as_ref()
                .ok_or_else(|| ProviderError::new("mail_invalid_draft"))?;
            let (draft, source) = draft(db.clone(), data.clone()).await.map_err(local)?;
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
            let accepted = hosted
                .send(token, draft_mode(&data.mode, source.as_deref())?, draft, id)
                .await?;
            update(
                db,
                id.into(),
                OperationState::Accepted,
                "smtp_queued",
                None,
                Some(accepted.remote_ids),
                None,
            )
            .await
            .map_err(local)
        }
        Action::SaveDraft { .. } => Err(ProviderError::new("mail_capability_unavailable")),
        _ => {
            let base = op
                .base_message
                .as_ref()
                .ok_or_else(|| ProviderError::new("mail_source_unavailable"))?;
            let current = hosted.message(token, &base.remote_id).await?;
            if current.remote_revision != base.remote_revision || current.is_read != base.is_read {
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
                Action::SetRead { is_read, .. } => {
                    hosted.set_read(token, &base.remote_id, *is_read).await?
                }
                Action::Delete { .. } => hosted.delete(token, &base.remote_id).await?,
                Action::Move { folder_id, .. } => {
                    let key = folder_id.clone();
                    let account = op.account_id.clone();
                    let remote = storage::internal(db.clone(), move |tx| {
                        match storage::load(tx, &key)?.and_then(|s| s.data) {
                            Some(Data::Folder(f))
                                if f.account_id == account && !f.remote_missing =>
                            {
                                Ok(f.remote_id)
                            }
                            _ => Err(ApiError::bad_request("mail_folder_not_found")),
                        }
                    })
                    .await
                    .map_err(local)?;
                    hosted.move_message(token, &base.remote_id, &remote).await?;
                }
                _ => return Err(ProviderError::new("mail_invalid_action")),
            }
            // MOVE assigns a new mailbox UID; reconcile both old and new identities.
            synchronize(db.clone(), op, &hosted, token)
                .await
                .map_err(ProviderError::uncertain)?;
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
    }
}

async fn synchronize(
    db: Arc<Database>,
    op: &OperationData,
    hosted: &Hosted,
    token: &str,
) -> providers::Result<()> {
    let folders = hosted.folders(token).await?.folders;
    let observed_folders = folders
        .iter()
        .map(|f| f.id.clone())
        .collect::<BTreeSet<_>>();
    let mut seen = BTreeSet::new();
    for folder in folders {
        let remote_folder = folder.id.clone();
        ingestion::folder(
            db.clone(),
            op.actor_id.clone(),
            op.account_id.clone(),
            folder,
        )
        .await
        .map_err(local)?;
        let mut start = 1;
        let mut validity = None;
        loop {
            let page = hosted.page(token, &remote_folder, start, validity).await?;
            validity = Some(page.uid_validity);
            for remote_id in page.ids {
                match hosted.message(token, &remote_id).await {
                    Ok(remote) => {
                        seen.insert(remote_id);
                        ingestion::message(
                            db.clone(),
                            op.actor_id.clone(),
                            op.account_id.clone(),
                            remote,
                        )
                        .await
                        .map_err(local)?;
                    }
                    Err(e) if e.code == "mail_remote_not_found" => {}
                    Err(e) => return Err(e),
                }
            }
            match page.next_uid {
                Some(next) => start = next,
                None => break,
            }
        }
    }
    let account = op.account_id.clone();
    let actor = op.actor_id.clone();
    let missing=storage::internal(db.clone(),move|tx|{
        let mut stmt=tx.prepare("SELECT remote_id FROM mail_remote_ids WHERE account_id=?1 AND kind='message'")?;
        let ids=stmt.query_map([&account],|r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?;drop(stmt);
        let mut stmt=tx.prepare("SELECT id,kind,version,deleted,data FROM mail_objects WHERE kind='folder' AND json_extract(data,'$.account_id')=?1")?;
        let folders=stmt.query_map([&account],Snapshot::from_row)?.collect::<Result<Vec<_>,_>>()?;drop(stmt);
        for mut s in folders {
            if let Some(Data::Folder(f))=&mut s.data && !observed_folders.contains(&f.remote_id)&&!f.remote_missing {
                f.remote_missing=true;s.version=s.version.checked_add(1).ok_or_else(ApiError::internal)?;
                effects::apply_effect(tx,&actor,Effect{id:effects::random_id()?,account_id:account.clone(),operation_id:None,kind:"source".into(),updates:vec![s]})?;
            }
        }
        Ok(ids.into_iter().filter(|id|!seen.contains(id)).collect::<Vec<_>>())
    }).await.map_err(local)?;
    for id in missing {
        ingestion::missing(db.clone(), op.actor_id.clone(), op.account_id.clone(), id)
            .await
            .map_err(local)?;
    }
    Ok(())
}

async fn observe_delivery(
    db: Arc<Database>,
    op: &OperationData,
    hosted: &Hosted,
) -> providers::Result<()> {
    let account = op.account_id.clone();
    let sends=storage::internal(db.clone(),move|tx|{
        let mut stmt=tx.prepare("SELECT id,kind,version,deleted,data FROM mail_objects WHERE kind='operation' AND json_extract(data,'$.account_id')=?1 AND json_extract(data,'$.state') IN ('accepted','unknown')")?;
        Ok(stmt.query_map([account],Snapshot::from_row)?.collect::<Result<Vec<_>,_>>()?)
    }).await.map_err(local)?;
    for mut s in sends {
        let Some(Data::Operation(d)) = &mut s.data else {
            continue;
        };
        if !matches!(d.action, Action::Send { .. }) || d.remote_ids.is_empty() {
            continue;
        }
        let (state, phase, error) = match hosted.delivery(&d.remote_ids).await? {
            Delivery::Queued => (OperationState::Accepted, "smtp_queued", None),
            Delivery::Deferred => (
                OperationState::Accepted,
                "smtp_deferred",
                Some("mail_smtp_temporary_failure".to_owned()),
            ),
            Delivery::PartialFailure => (
                OperationState::Accepted,
                "smtp_partial_failure",
                Some("mail_smtp_partial_failure".to_owned()),
            ),
            Delivery::Delivered => (OperationState::Confirmed, "smtp_delivered", None),
            Delivery::Failed => (
                OperationState::Failed,
                "smtp_failed",
                Some("mail_smtp_permanent_failure".to_owned()),
            ),
            Delivery::Unobserved => (OperationState::Accepted, "smtp_unobserved", None),
        };
        if d.state == state && d.phase == phase && d.error == error {
            continue;
        }
        d.state = state;
        d.phase = phase.into();
        d.error = error;
        let actor = d.actor_id.clone();
        let account = d.account_id.clone();
        s.version = s
            .version
            .checked_add(1)
            .ok_or_else(|| ProviderError::new("mail_local_operation_failed"))?;
        storage::internal(db.clone(), move |tx| {
            effects::apply_effect(
                tx,
                &actor,
                Effect {
                    id: effects::random_id()?,
                    account_id: account,
                    operation_id: Some(s.id.clone()),
                    kind: "delivery".into(),
                    updates: vec![s],
                },
            )?;
            Ok(())
        })
        .await
        .map_err(local)?;
    }
    Ok(())
}
