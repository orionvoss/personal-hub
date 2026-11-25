use super::{local, update};
use crate::core::{http::ApiError, storage::Database};
use crate::modules::mail::{
    AccountData, Action, Address, Data, DraftData, OperationData, OperationState, Provider,
    config::Config,
    effects,
    providers::{self, ProviderError, cloud::Cloud, graph::Graph},
    storage,
};
use rusqlite::OptionalExtension;
use std::sync::Arc;

pub(super) fn draft_mode<'a>(
    mode: &str,
    source: Option<&'a str>,
) -> providers::Result<providers::DraftMode<'a>> {
    Ok(match (mode, source) {
        ("new", _) => providers::DraftMode::New,
        ("reply", Some(id)) => providers::DraftMode::Reply(id),
        ("reply_all", Some(id)) => providers::DraftMode::ReplyAll(id),
        ("forward", Some(id)) => providers::DraftMode::Forward(id),
        _ => return Err(ProviderError::new("mail_source_unavailable")),
    })
}

pub(super) async fn draft(
    db: Arc<Database>,
    d: DraftData,
) -> Result<(providers::Draft, Option<String>), ApiError> {
    storage::internal(db, move |tx| {
        let source = d
            .source_message_id
            .as_ref()
            .map(|id| match storage::load(tx, id)?.and_then(|s| s.data) {
                Some(Data::Message(m)) if m.account_id == d.account_id && !m.remote_missing => {
                    Ok(m.remote_id)
                }
                _ => Err(ApiError::bad_request("mail_source_unavailable")),
            })
            .transpose()?;
        let mut attachments = vec![];
        for a in d.attachments {
            let bytes = storage::blob(tx, &a.hash)?;
            if bytes.len() as u64 != a.bytes || storage::hash_bytes(&bytes) != a.hash {
                return Err(ApiError::internal());
            }
            attachments.push(providers::Upload {
                name: a.name,
                content_type: a.content_type,
                bytes,
            });
        }
        let convert = |v: Vec<Address>| {
            v.into_iter()
                .map(|a| providers::Address {
                    name: a.name,
                    address: a.address,
                })
                .collect()
        };
        Ok((
            providers::Draft {
                subject: d.subject,
                body_text: d.body_text,
                body_html: String::new(),
                to: convert(d.to),
                cc: convert(d.cc),
                bcc: convert(d.bcc),
                attachments,
            },
            source,
        ))
    })
    .await
}

pub(super) async fn graph_draft(
    db: Arc<Database>,
    id: &str,
    op: &OperationData,
    graph: &Graph,
    token: &str,
    draft: &providers::Draft,
    source: Option<&str>,
) -> providers::Result<()> {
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
    // A separately acknowledged attempt is a new outgoing message. It must not
    // mutate or resend the uncertain attempt's remote draft.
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
        let current = graph.message(token, &remote).await?;
        if !current.is_draft || current.remote_revision != revision {
            effects::message(
                db.clone(),
                op.actor_id.clone(),
                op.account_id.clone(),
                current,
            )
            .await
            .map_err(local)?;
            return Err(ProviderError::new("mail_source_changed"));
        }
        remote
    } else {
        graph
            .create_draft(
                token,
                draft_mode(
                    &op.frozen_draft
                        .as_ref()
                        .ok_or_else(|| ProviderError::new("mail_invalid_draft"))?
                        .mode,
                    source,
                )?,
                draft,
            )
            .await?
            .id
    };
    update(
        db.clone(),
        id.into(),
        OperationState::InFlight,
        "remote_draft",
        Some(remote_id.clone()),
        None,
        None,
    )
    .await
    .map_err(local)?;
    graph.patch_draft(token, &remote_id, draft).await?;
    let current = graph.message(token, &remote_id).await?;
    // Reconcile actual attachment bytes, never append the same upload on a receipt retry.
    let mut wanted = vec![false; draft.attachments.len()];
    for a in current.attachments {
        let found = draft
            .attachments
            .iter()
            .enumerate()
            .find(|(i, w)| {
                !wanted[*i]
                    && w.name == a.name
                    && w.content_type == a.content_type
                    && a.bytes.as_ref() == Some(&w.bytes)
            })
            .map(|(i, _)| i);
        if let Some(i) = found {
            wanted[i] = true;
        } else {
            graph
                .delete_attachment(token, &remote_id, &a.remote_id)
                .await?;
        }
    }
    update(
        db.clone(),
        id.into(),
        OperationState::InFlight,
        "attachments",
        None,
        None,
        None,
    )
    .await
    .map_err(local)?;
    for (i, a) in draft.attachments.iter().enumerate() {
        if !wanted[i] {
            graph.upload_attachment(token, &remote_id, a).await?;
        }
    }
    let remote = graph.message(token, &remote_id).await?;
    let revision = remote.remote_revision.clone();
    effects::message(
        db.clone(),
        op.actor_id.clone(),
        op.account_id.clone(),
        remote,
    )
    .await
    .map_err(local)?;
    let account = op.account_id.clone();
    let linked = remote_id.clone();
    storage::internal(db.clone(), move |tx| {
        tx.execute("INSERT INTO mail_draft_links(draft_id,account_id,remote_id,draft_version,remote_revision) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(draft_id) DO UPDATE SET remote_id=excluded.remote_id,draft_version=excluded.draft_version,remote_revision=excluded.remote_revision", (draft_id, account, linked, version, revision))?;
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
    let accepted = graph.send(token, &remote_id).await?;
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
                effects::message(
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
                    effects::message(
                        db.clone(),
                        op.actor_id.clone(),
                        op.account_id.clone(),
                        remote,
                    )
                    .await
                    .map_err(local)?;
                }
                Err(e) if e.code == "mail_remote_not_found" => {
                    effects::missing(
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
                effects::message(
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
                    effects::message(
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
                    effects::missing(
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
