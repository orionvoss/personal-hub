//! Explicit, idempotent per-account pulling against durable cursors.
mod gmail;
mod hosted;
mod sync;

use crate::core::{
    http::{ApiError, Reply},
    identity::{self, Credential, valid_id},
    storage::Database,
    sync as core_sync,
};
use crate::modules::mail::{
    AccountData, Data, Effect, Provider,
    config::Config,
    effects, oauth,
    providers::{self, ProviderError, gmail::Gmail, graph::Graph},
    storage,
};
use axum::http::HeaderMap;
use rusqlite::OptionalExtension;
use serde_json::json;
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::task::AbortHandle;

pub(super) type Cursors = Vec<(String, String)>;
type Jobs = BTreeMap<(String, String), AbortHandle>;
static STOPPING: AtomicBool = AtomicBool::new(false);

pub(super) struct SyncJob {
    account_id: String,
    actor_id: String,
    request_id: String,
}

fn jobs() -> &'static Mutex<Jobs> {
    static JOBS: OnceLock<Mutex<Jobs>> = OnceLock::new();
    JOBS.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn local(_: ApiError) -> ProviderError {
    ProviderError::new("mail_local_operation_failed")
}

fn is_poison(e: &ProviderError) -> bool {
    matches!(
        e.code,
        "mail_invalid_mime"
            | "mail_invalid_mime_encoding"
            | "mail_content_incomplete"
            | "mail_remote_content_too_large"
            | "mail_remote_message_too_large"
            | "mail_invalid_remote_date"
            | "mail_invalid_remote_response"
            | "mail_invalid_remote_id"
    )
}
async fn store_message(
    db: Arc<Database>,
    op: &SyncJob,
    remote: providers::RemoteMessage,
) -> providers::Result<()> {
    match effects::message(db, op.actor_id.clone(), op.account_id.clone(), remote).await {
        Ok(_) => Ok(()),
        Err(e) if matches!(e.code, "mail_blob_limit" | "mail_message_limit") => Ok(()),
        Err(e) => Err(local(e)),
    }
}

pub(super) fn is_fatal(error: &ProviderError) -> bool {
    matches!(
        error.code,
        "mail_authorization_required"
            | "mail_local_operation_failed"
            | "mail_delta_expired"
            | "mail_invalid_credentials"
    )
}

pub(super) async fn save_cursor(
    db: Arc<Database>,
    account_id: String,
    scope: String,
    cursor_json: String,
) -> providers::Result<()> {
    storage::internal(db, move |tx| {
        tx.execute(
            "INSERT INTO mail_cursors(account_id,scope,cursor_json) VALUES(?1,?2,?3)
             ON CONFLICT(account_id,scope) DO UPDATE SET cursor_json=excluded.cursor_json",
            (account_id, scope, cursor_json),
        )?;
        Ok(())
    })
    .await
    .map_err(local)
}

pub(crate) async fn trigger(
    db: Arc<Database>,
    headers: HeaderMap,
    account_id: String,
    request_id: String,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    // Keep the commit-to-worker handoff alive if the HTTP caller disconnects.
    tokio::spawn(trigger_owned(
        db, credential, headers, account_id, request_id,
    ))
    .await
    .map_err(|_| ApiError::internal())?
}

async fn trigger_owned(
    db: Arc<Database>,
    credential: Credential,
    headers: HeaderMap,
    account_id: String,
    request_id: String,
) -> Result<Reply, ApiError> {
    let (reply, start) = identity::authorized(db.clone(), credential, move |tx, device| {
        core_sync::check_generation(&headers, &device)?;
        if !valid_id(&account_id) || !valid_id(&request_id) {
            return Err(ApiError::bad_request("invalid_mail_sync_request"));
        }
        let actor_id = device.receipt_namespace;
        let prior = tx.query_row(
            "SELECT account_id,generation,started_at FROM mail_sync_runs WHERE actor_id=?1 AND request_id=?2",
            (&actor_id, &request_id),
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)),
        ).optional()?;
        if let Some((account, generation, started)) = prior {
            if account != account_id || generation != device.sync_generation {
                return Err(ApiError::conflict("idempotency_key_reused"));
            }
            return Ok((receipt(&account_id, &request_id, started), None));
        }
        if STOPPING.load(Ordering::SeqCst) {
            return Err(ApiError::conflict("mail_server_stopping"));
        }
        let Some(Data::Account(account)) = storage::load(tx, &account_id)?.and_then(|s| s.data) else {
            return Err(ApiError::not_found("mail_account_not_found"));
        };
        if !account.enabled || account.status != "ready" {
            return Err(ApiError::conflict("mail_account_not_ready"));
        }
        let busy: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM mail_sync_runs WHERE account_id=?1 AND state='running')",
            [&account_id],
            |r| r.get(0),
        )?;
        if busy {
            return Err(ApiError::conflict("mail_account_busy"));
        }
        let started = oauth::now();
        tx.execute(
            "INSERT INTO mail_sync_runs(actor_id,request_id,account_id,generation,started_at,state) VALUES(?1,?2,?3,?4,?5,'running')",
            (&actor_id, &request_id, &account_id, &device.sync_generation, started),
        )?;
        let reply = receipt(&account_id, &request_id, started);
        Ok((reply, Some((SyncJob { account_id, actor_id, request_id }, account))))
    }).await?;

    if let Some((job, account)) = start {
        let mut active = jobs().lock().map_err(|_| ApiError::internal())?;
        if !STOPPING.load(Ordering::SeqCst) {
            let key = (job.actor_id.clone(), job.request_id.clone());
            let remove = key.clone();
            let task = tokio::spawn(async move {
                run(db, job, account).await;
                if let Ok(mut active) = jobs().lock() {
                    active.remove(&remove);
                }
            });
            active.insert(key, task.abort_handle());
        }
    }
    Ok(reply)
}

fn receipt(account: &str, request: &str, started: i64) -> Reply {
    Reply::ok(json!({"sync":{"account_id":account,"request_id":request,"started_at":started}}))
}

pub(crate) async fn status(
    db: Arc<Database>,
    headers: HeaderMap,
    account: Option<String>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    identity::authorized_read(db, credential, move |tx, device| {
        core_sync::check_generation(&headers, &device)?;
        let mut stmt = tx.prepare(
            "SELECT account_id,request_id,started_at,finished_at,state,error
             FROM mail_sync_runs WHERE rowid IN (SELECT max(rowid) FROM mail_sync_runs
             WHERE ?1 IS NULL OR account_id=?1 GROUP BY account_id)
             ORDER BY rowid DESC LIMIT 100",
        )?;
        let rows = stmt
            .query_map([&account], |r| {
                Ok(
                    json!({"account_id":r.get::<_, String>(0)?,"request_id":r.get::<_, String>(1)?,
                "started_at":r.get::<_, i64>(2)?,"finished_at":r.get::<_, Option<i64>>(3)?,
                "state":r.get::<_, String>(4)?,"error":r.get::<_, Option<String>>(5)?}),
                )
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Reply::ok(if account.is_some() {
            json!({"sync":rows.first()})
        } else {
            json!({"items":rows})
        }))
    })
    .await
}

pub(crate) async fn recover_inflight(db: Arc<Database>) -> Result<(), String> {
    storage::internal(db, |tx| {
        tx.execute(
            "UPDATE mail_sync_runs SET state='interrupted',finished_at=max(started_at,?1),error='mail_execution_interrupted' WHERE state='running'",
            [oauth::now()],
        )?;
        Ok(())
    }).await.map_err(|_| "mail_recovery_failed".into())
}

pub(crate) async fn shutdown(db: Arc<Database>) -> Result<(), String> {
    {
        let mut all = jobs().lock().map_err(|_| "mail_shutdown_failed")?;
        STOPPING.store(true, Ordering::SeqCst);
        for handle in all.values() {
            handle.abort();
        }
        all.clear();
    }
    recover_inflight(db).await
}

/// Refresh only the authenticated provider credential; callers decide which reads may retry.
async fn access_token(db: Arc<Database>, op: &SyncJob, force: bool) -> providers::Result<String> {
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
    .map_err(|e| ProviderError::new(e.code))?;
    let credentials = oauth::credentials_with_refresh(db, op.account_id.clone(), &account, force)
        .await
        .map_err(|e| ProviderError::new(e.code))?;
    credentials["access_token"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| ProviderError::new("mail_authorization_required"))
}

async fn run(db: Arc<Database>, job: SyncJob, account: AccountData) {
    let result = perform(db.clone(), &job, &account).await;
    let (state, cursors, error) = match result {
        Ok(cursors) => ("complete", cursors, None),
        Err(error) => {
            tracing::warn!(
                component = "mail",
                operation = "sync",
                provider = account.provider.as_str(),
                code = error.code,
                "mail receive sync failed"
            );
            ("failed", vec![], Some(error.code))
        }
    };
    let actor = job.actor_id.clone();
    let request = job.request_id.clone();
    if finish(db.clone(), job, state, cursors, error)
        .await
        .is_err()
    {
        tracing::warn!(
            code = "mail_local_operation_failed",
            "mail receive sync result could not be saved"
        );
        // If publishing fails, keep the original cursor. A process restart
        // can still mark the durable running row as interrupted.
        let _ = storage::internal(db, move |tx| {
            tx.execute("UPDATE mail_sync_runs SET state='failed',finished_at=max(started_at,?1),error='mail_local_operation_failed' WHERE actor_id=?2 AND request_id=?3 AND state='running'",
                (oauth::now(), actor, request))?;
            Ok(())
        }).await;
    }
}

async fn finish(
    db: Arc<Database>,
    job: SyncJob,
    state: &'static str,
    cursors: Cursors,
    error: Option<&'static str>,
) -> Result<(), ApiError> {
    storage::internal(db, move |tx| {
        let now = oauth::now();
        let updated = tx.execute(
            "UPDATE mail_sync_runs SET state=?1,finished_at=max(started_at,?2),error=?3 WHERE actor_id=?4 AND request_id=?5 AND state='running'",
            (state, now, error, &job.actor_id, &job.request_id),
        )?;
        if updated == 0 {
            return Ok(());
        }
        for (scope, cursor) in cursors {
            tx.execute("INSERT INTO mail_cursors(account_id,scope,cursor_json) VALUES(?1,?2,?3) ON CONFLICT(account_id,scope) DO UPDATE SET cursor_json=excluded.cursor_json",
                (&job.account_id, scope, cursor))?;
        }
        let mut snapshot = storage::load(tx, &job.account_id)?.ok_or_else(ApiError::internal)?;
        let Some(Data::Account(account)) = &mut snapshot.data else {
            return Err(ApiError::internal());
        };
        account.error = error.map(str::to_owned);
        if error == Some("mail_authorization_required") {
            account.status = "expired".into();
        } else if error.is_none() {
            account.last_sync_at = Some(chrono::DateTime::from_timestamp(now, 0)
                .ok_or_else(ApiError::internal)?.to_rfc3339());
        }
        snapshot.version = snapshot.version.checked_add(1).ok_or_else(ApiError::internal)?;
        effects::apply_effect(tx, &job.actor_id, Effect {
            id: effects::random_id()?,
            account_id: job.account_id,
            kind: "source".into(),
            updates: vec![snapshot],
        })?;
        Ok(())
    }).await
}

async fn perform(
    db: Arc<Database>,
    job: &SyncJob,
    account: &AccountData,
) -> providers::Result<Cursors> {
    let config = Config::load()?;
    let secret = oauth::credentials(db.clone(), job.account_id.clone(), account)
        .await
        .map_err(|e| ProviderError::new(e.code))?;
    if account.provider == Provider::Hosted {
        hosted::perform(db, job, &config, &secret).await?;
        return Ok(vec![]);
    }
    let token = secret["access_token"]
        .as_str()
        .ok_or_else(|| ProviderError::new("mail_authorization_required"))?;
    match account.provider {
        Provider::Graph => sync::graph_sync(db, job, &Graph::new(&config)?, token).await,
        Provider::Gmail => gmail::sync(db, job, &Gmail::new(&config)?, token).await,
        _ => Err(ProviderError::new("mail_provider_unavailable")),
    }
}
