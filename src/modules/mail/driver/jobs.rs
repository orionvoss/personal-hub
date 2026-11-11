use super::dispatch::run;
use crate::core::{
    http::{ApiError, Reply},
    identity::{self, Credential},
    storage::Database,
    sync,
};
use crate::modules::mail::{commands, effects, model::*, storage};
use axum::http::HeaderMap;
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::task::AbortHandle;
type Jobs = BTreeMap<String, Option<AbortHandle>>;
static STOPPING: AtomicBool = AtomicBool::new(false);
fn jobs() -> &'static Mutex<Jobs> {
    static JOBS: OnceLock<Mutex<Jobs>> = OnceLock::new();
    JOBS.get_or_init(|| Mutex::new(BTreeMap::new()))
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
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check_entity("mail")?;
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
