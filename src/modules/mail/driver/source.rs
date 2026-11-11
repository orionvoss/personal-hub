use super::{local, state::update};
use crate::core::{http::ApiError, storage::Database};
use crate::modules::mail::{
    config::Config,
    ingestion,
    model::*,
    providers::{self, ProviderError, cloud::Cloud, graph::Graph},
    storage,
};
use std::sync::Arc;

pub(super) async fn source_action(
    db: Arc<Database>,
    id: &str,
    op: &OperationData,
    a: &AccountData,
    config: &Config,
    token: &str,
) -> providers::Result<()> {
    let base = op
        .base_message
        .as_ref()
        .ok_or_else(|| ProviderError::new("mail_source_unavailable"))?;
    match a.provider {
        Provider::Gmail => {
            return super::gmail::source(db, id, op, &providers::gmail::Gmail::new(config)?, token)
                .await;
        }
        Provider::Hosted => return Err(ProviderError::new("mail_invalid_action")),
        Provider::Graph => {
            let graph = Graph::new(config)?;
            let current = graph.message(token, &base.remote_id).await?;
            if current.remote_revision != base.remote_revision
                || current.is_read != base.is_read
                || !base.folder_ids.contains(&storage::source_id(
                    "folder",
                    &op.account_id,
                    &current.folder_id,
                ))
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
                Action::SetRead { is_read, .. } => {
                    graph.set_read(token, &base.remote_id, *is_read).await?;
                }
                Action::Move { folder_id, .. } => {
                    let key = folder_id.clone();
                    let account = op.account_id.clone();
                    let remote = storage::internal(db.clone(), move |tx| {
                        match storage::load(tx, &key)?.and_then(|s| s.data) {
                            Some(Data::Folder(f)) if f.account_id == account => Ok(f.remote_id),
                            _ => Err(ApiError::bad_request("mail_folder_not_found")),
                        }
                    })
                    .await
                    .map_err(local)?;
                    graph.move_message(token, &base.remote_id, &remote).await?;
                }
                Action::Delete { .. } => graph.delete(token, &base.remote_id, false).await?,
                _ => return Err(ProviderError::new("mail_invalid_action")),
            }
            match graph.message(token, &base.remote_id).await {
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
                        base.remote_id.clone(),
                    )
                    .await
                    .map_err(local)?;
                }
                Err(e) => return Err(e.uncertain()),
            }
        }
        Provider::CloudMail => {
            let cloud = Cloud::new(config, &a.config_id)?;
            let mailbox = cloud
                .sync(
                    token,
                    a.remote_id
                        .as_deref()
                        .ok_or_else(|| ProviderError::new("mail_account_not_ready"))?,
                )
                .await?;
            let remote = mailbox
                .messages
                .into_iter()
                .find(|m| m.id == base.remote_id)
                .ok_or_else(|| ProviderError::new("mail_source_changed"))?;
            if remote.is_read != base.is_read || remote.remote_revision != base.remote_revision {
                let remote = cloud.hydrate(token, &remote).await?;
                ingestion::message(
                    db.clone(),
                    op.actor_id.clone(),
                    op.account_id.clone(),
                    remote,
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
            match op.action {
                Action::SetRead { is_read, .. } => {
                    cloud.set_read(token, &base.remote_id, is_read).await?;
                    // The source revision hashes the raw record, including its
                    // read flag. Observe the acknowledged mutation before storing
                    // it, otherwise the next action conflicts with our own write.
                    let observed = cloud
                        .sync(
                            token,
                            a.remote_id
                                .as_deref()
                                .ok_or_else(|| ProviderError::new("mail_account_not_ready"))?,
                        )
                        .await
                        .map_err(ProviderError::uncertain)?
                        .messages
                        .into_iter()
                        .find(|m| m.id == base.remote_id)
                        .ok_or_else(|| ProviderError::new("mail_remote_not_found").uncertain())?;
                    let remote = cloud
                        .hydrate(token, &observed)
                        .await
                        .map_err(ProviderError::uncertain)?;
                    ingestion::message(
                        db.clone(),
                        op.actor_id.clone(),
                        op.account_id.clone(),
                        remote,
                    )
                    .await
                    .map_err(local)?;
                }
                Action::Delete { .. } => {
                    cloud.delete(token, &base.remote_id).await?;
                    ingestion::missing(
                        db.clone(),
                        op.actor_id.clone(),
                        op.account_id.clone(),
                        base.remote_id.clone(),
                    )
                    .await
                    .map_err(local)?;
                }
                _ => return Err(ProviderError::new("mail_capability_unavailable")),
            }
        }
    }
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
