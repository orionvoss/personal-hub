//! Explicit, bounded mail jobs. A stored receipt is never a trigger to resend.
mod actions;
mod gmail;
mod hosted;
mod sync;

use crate::core::{
    http::{ApiError, Reply},
    identity::{self, Credential, Scope},
    storage::Database,
    sync as core_sync,
};
use crate::modules::mail::{
    AccountData, Action, Data, Effect, Mutation, OperationData, OperationState, Provider, Snapshot,
    commands,
    config::Config,
    effects, oauth,
    providers::{self, ProviderError, cloud::Cloud, gmail::Gmail, graph::Graph},
    storage,
};
use actions::{draft, draft_mode, graph_draft, source_action};
use axum::http::HeaderMap;
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};
use sync::{cloud_sync, graph_sync};
use tokio::task::AbortHandle;

type Jobs = BTreeMap<String, Option<AbortHandle>>;
static STOPPING: AtomicBool = AtomicBool::new(false);

fn jobs() -> &'static Mutex<Jobs> {
    static JOBS: OnceLock<Mutex<Jobs>> = OnceLock::new();
    JOBS.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn local(_: ApiError) -> ProviderError {
    ProviderError::new("mail_local_operation_failed").uncertain()
}

pub(crate) async fn execute(
    db: Arc<Database>,
    headers: HeaderMap,
    request: Mutation,
) -> Result<Reply, ApiError> {
    // A client disconnect must not cancel the commit-to-start handoff or leave
    // an account reservation without a worker. This task performs no retries.
    tokio::spawn(execute_owned(db, headers, request))
        .await
        .map_err(|_| ApiError::internal())?
}

async fn execute_owned(
    db: Arc<Database>,
    headers: HeaderMap,
    request: Mutation,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    let reserved = Arc::new(Mutex::new(None::<String>));
    let track = reserved.clone();
    let result = identity::authorized(db.clone(), credential, move |tx, device| {
        core_sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Mail)?;
        let cached: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM mail_requests WHERE device_id=?1 AND request_id=?2)",
            (&device.device_id, &request.request_id),
            |r| r.get(0),
        )?;
        if cached {
            return Ok((commands::mutate(tx, device, request)?, None));
        }
        let snapshot = storage::load(tx, &request.mail_object_id)?
            .ok_or_else(|| ApiError::not_found("mail_operation_not_found"))?;
        let Some(Data::Operation(op)) = &snapshot.data else {
            return Err(ApiError::bad_request("mail_kind_mismatch"));
        };
        let account = op.account_id.clone();
        {
            let mut all = jobs().lock().map_err(|_| ApiError::internal())?;
            if STOPPING.load(Ordering::SeqCst) {
                return Err(ApiError::conflict("mail_server_stopping"));
            }
            if all.contains_key(&account) {
                return Err(ApiError::conflict("mail_account_busy"));
            }
            all.insert(account.clone(), None);
        }
        *track.lock().map_err(|_| ApiError::internal())? = Some(account.clone());
        let id = request.mail_object_id.clone();
        let reply = commands::mutate(tx, device, request)?;
        let start = reply.status.is_success().then_some((id, account));
        Ok((reply, start))
    })
    .await;
    match result {
        Ok((reply, Some((id, account)))) => {
            let task_db = db.clone();
            let task_account = account.clone();
            // Hold the registry lock until the handle is installed, so a very fast job
            // cannot remove its reservation before insertion.
            let mut all = jobs().lock().map_err(|_| ApiError::internal())?;
            if STOPPING.load(Ordering::SeqCst) {
                all.remove(&account);
                return Ok(reply);
            }
            let task = tokio::spawn(async move {
                run(task_db, id).await;
                if let Ok(mut all) = jobs().lock() {
                    all.remove(&task_account);
                }
            });
            all.insert(account, Some(task.abort_handle()));
            Ok(reply)
        }
        other => {
            if let Some(account) = reserved.lock().map_err(|_| ApiError::internal())?.take() {
                jobs()
                    .lock()
                    .map_err(|_| ApiError::internal())?
                    .remove(&account);
            }
            other.map(|(reply, _)| reply)
        }
    }
}

pub(crate) async fn recover_inflight(db: Arc<Database>) -> Result<(), String> {
    storage::internal(db, |tx| {
        let mut stmt = tx.prepare("SELECT id,kind,version,deleted,data FROM mail_objects WHERE kind='operation' AND json_extract(data,'$.state')='in_flight'")?;
        let rows = stmt.query_map([], Snapshot::from_row)?.collect::<Result<Vec<_>, _>>()?;
        drop(stmt);
        for mut s in rows {
            let Some(Data::Operation(op)) = &mut s.data else { continue; };
            op.state = OperationState::Unknown;
            op.error = Some("mail_execution_interrupted".into());
            let actor = op.actor_id.clone();
            let account = op.account_id.clone();
            s.version = s.version.checked_add(1).ok_or_else(ApiError::internal)?;
            effects::apply_effect(tx, &actor, Effect {
                id: effects::random_id()?,
                account_id: account,
                operation_id: Some(s.id.clone()),
                kind: "recovery".into(),
                updates: vec![s]
            })?;
        }
        Ok(())
    }).await.map_err(|_| "mail_recovery_failed".into())
}

pub(crate) async fn shutdown(db: Arc<Database>) -> Result<(), String> {
    {
        let mut all = jobs().lock().map_err(|_| "mail_shutdown_failed")?;
        STOPPING.store(true, Ordering::SeqCst);
        for handle in all.values().flatten() {
            handle.abort();
        }
        all.clear();
    }
    // Abort stops network futures. Database work already queued completes before this transaction.
    tokio::task::yield_now().await;
    recover_inflight(db).await
}

/// Refresh only the authenticated provider credential; callers decide which reads may retry.
async fn access_token(
    db: Arc<Database>,
    op: &OperationData,
    force: bool,
) -> providers::Result<String> {
    let account_id = op.account_id.clone();
    let account = storage::internal(db.clone(), move |tx| {
        match storage::load(tx, &account_id)?.and_then(|s| s.data) {
            Some(Data::Account(
                a @ AccountData {
                    provider: Provider::Graph | Provider::Gmail,
                    enabled: true,
                    ..
                },
            )) => Ok(a),
            _ => Err(ApiError::bad_request("mail_authorization_required")),
        }
    })
    .await
    .map_err(|_| ProviderError::new("mail_authorization_required"))?;
    let credentials = oauth::credentials_with_refresh(db, op.account_id.clone(), &account, force)
        .await
        .map_err(|_| ProviderError::new("mail_authorization_required"))?;
    credentials["access_token"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| ProviderError::new("mail_authorization_required"))
}

async fn operation(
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

async fn update(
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

async fn account_status(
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

async fn run(db: Arc<Database>, id: String) {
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
        return hosted::perform(db, id, op, account, &config, &secret).await;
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
            Provider::Gmail => gmail::sync(db.clone(), op, &Gmail::new(&config)?, token).await?,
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
            return gmail::draft(db, id, op, account, &Gmail::new(&config)?, token).await;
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
