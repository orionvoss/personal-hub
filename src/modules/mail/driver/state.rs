use crate::core::{http::ApiError, storage::Database};
use crate::modules::mail::{effects, model::*, oauth, storage};
use std::sync::Arc;

pub(super) async fn operation(
    db: Arc<Database>,
    id: String,
) -> Result<(OperationData, AccountData), ApiError> {
    storage::internal(db, move |tx| {
        let s = storage::load(tx, &id)?.ok_or_else(ApiError::internal)?;
        let Some(Data::Operation(op)) = s.data else {
            return Err(ApiError::internal());
        };
        let Some(Data::Account(a)) = storage::load(tx, &op.account_id)?.and_then(|s| s.data) else {
            return Err(ApiError::internal());
        };
        Ok((*op, a))
    })
    .await
}
pub(super) async fn update(
    db: Arc<Database>,
    id: String,
    state: OperationState,
    phase: &'static str,
    remote: Option<String>,
    ids: Option<Vec<String>>,
    error: Option<&'static str>,
) -> Result<(), ApiError> {
    storage::internal(db, move |tx| {
        let mut s = storage::load(tx, &id)?.ok_or_else(ApiError::internal)?;
        let Some(Data::Operation(op)) = &mut s.data else {
            return Err(ApiError::internal());
        };
        if !matches!(
            op.state,
            OperationState::InFlight | OperationState::Accepted | OperationState::Unknown
        ) {
            return Ok(());
        }
        op.state = state;
        op.phase = phase.into();
        if remote.is_some() {
            op.remote_draft_id = remote;
        }
        if let Some(ids) = ids {
            op.remote_ids = ids;
        }
        op.error = error.map(str::to_owned);
        let actor = op.actor_id.clone();
        let account = op.account_id.clone();
        s.version = s.version.checked_add(1).ok_or_else(ApiError::internal)?;
        effects::apply_effect(
            tx,
            &actor,
            Effect {
                id: effects::random_id()?,
                account_id: account,
                operation_id: Some(id),
                kind: "execution".into(),
                updates: vec![s],
            },
        )?;
        Ok(())
    })
    .await
}
pub(super) async fn account_status(
    db: Arc<Database>,
    op: &OperationData,
    error: Option<&'static str>,
) -> Result<(), ApiError> {
    let account = op.account_id.clone();
    let actor = op.actor_id.clone();
    storage::internal(db, move |tx| {
        let mut s = storage::load(tx, &account)?.ok_or_else(ApiError::internal)?;
        let Some(Data::Account(a)) = &mut s.data else {
            return Err(ApiError::internal());
        };
        a.error = error.map(str::to_owned);
        if matches!(
            error,
            Some("mail_authorization_required" | "mail_remote_unauthorized")
        ) {
            a.status = "expired".into();
        } else if error.is_none() {
            a.status = "ready".into();
            a.last_sync_at = Some(
                chrono::DateTime::from_timestamp(oauth::now(), 0)
                    .ok_or_else(ApiError::internal)?
                    .to_rfc3339(),
            );
        }
        s.version = s.version.checked_add(1).ok_or_else(ApiError::internal)?;
        effects::apply_effect(
            tx,
            &actor,
            Effect {
                id: effects::random_id()?,
                account_id: account,
                operation_id: None,
                kind: "source".into(),
                updates: vec![s],
            },
        )?;
        Ok(())
    })
    .await
}
