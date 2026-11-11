use super::{
    drafts::{draft, draft_mode, graph_draft},
    local,
    source::source_action,
    state::{account_status, operation, update},
    sync::{cloud_sync, graph_sync},
};
use crate::core::storage::Database;
use crate::modules::mail::{
    config::Config,
    model::*,
    oauth,
    providers::{self, ProviderError, cloud::Cloud, gmail::Gmail, graph::Graph},
};
use std::sync::Arc;

pub(super) async fn run(db: Arc<Database>, id: String) {
    let Ok((op, account)) = operation(db.clone(), id.clone()).await else {
        return;
    };
    let result = perform(db.clone(), &id, &op, &account).await;
    if let Err(e) = result {
        let state = if e.code == "mail_source_changed" {
            OperationState::Conflict
        } else if e.uncertain {
            OperationState::Unknown
        } else {
            OperationState::Failed
        };
        let _ = update(db.clone(), id, state, "done", None, None, Some(e.code)).await;
        if matches!(op.action, Action::Sync {}) || e.code == "mail_authorization_required" {
            let _ = account_status(db, &op, Some(e.code)).await;
        }
    }
}
async fn perform(
    db: Arc<Database>,
    id: &str,
    op: &OperationData,
    account: &AccountData,
) -> providers::Result<()> {
    let config = Config::load()?;
    let secret = oauth::credentials(db.clone(), op.account_id.clone(), account)
        .await
        .map_err(|_| ProviderError::new("mail_authorization_required"))?;
    if account.provider == Provider::Hosted {
        return super::hosted::perform(db, id, op, account, &config, &secret).await;
    }
    let token = secret[if matches!(account.provider, Provider::Graph | Provider::Gmail) {
        "access_token"
    } else {
        "token"
    }]
    .as_str()
    .ok_or_else(|| ProviderError::new("mail_authorization_required"))?;
    if matches!(op.action, Action::Sync {}) {
        match account.provider {
            Provider::Graph => graph_sync(db.clone(), op, &Graph::new(&config)?, token).await?,
            Provider::Gmail => {
                super::gmail::sync(db.clone(), op, &Gmail::new(&config)?, token).await?
            }
            Provider::Hosted => return Err(ProviderError::new("mail_invalid_action")),
            Provider::CloudMail => {
                cloud_sync(
                    db.clone(),
                    op,
                    account,
                    &Cloud::new(&config, &account.config_id)?,
                    token,
                )
                .await?
            }
        }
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
        .map_err(local)?;
        return Ok(());
    }
    if matches!(op.action, Action::Send { .. } | Action::SaveDraft { .. }) {
        // Gmail owns MIME assembly and loads the frozen attachments itself.
        // Dispatch before generic hydration to avoid a second full blob copy.
        if account.provider == Provider::Gmail {
            return super::gmail::draft(db, id, op, account, &Gmail::new(&config)?, token).await;
        }
        let data = op
            .frozen_draft
            .as_ref()
            .ok_or_else(|| ProviderError::new("mail_invalid_draft"))?;
        let (draft, source) = draft(db.clone(), data.clone()).await.map_err(local)?;
        match account.provider {
            Provider::Gmail | Provider::Hosted => Err(ProviderError::new("mail_invalid_action")),
            Provider::Graph => {
                graph_draft(
                    db,
                    id,
                    op,
                    &Graph::new(&config)?,
                    token,
                    &draft,
                    source.as_deref(),
                )
                .await
            }
            Provider::CloudMail => {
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
                let accepted = Cloud::new(&config, &account.config_id)?
                    .send(
                        token,
                        account
                            .remote_id
                            .as_deref()
                            .ok_or_else(|| ProviderError::new("mail_account_not_ready"))?,
                        &account.label,
                        draft_mode(&data.mode, source.as_deref())?,
                        &draft,
                    )
                    .await?;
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
        }
    } else {
        source_action(db, id, op, account, &config, token).await
    }
}
