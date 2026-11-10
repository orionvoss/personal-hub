//! Explicit, bounded mail jobs. A stored receipt is never a trigger to resend.
use super::{
    commands,
    config::Config,
    effects, ingestion,
    model::*,
    oauth,
    providers::{self, ProviderError, cloud::Cloud, graph::Graph},
    storage,
};
use crate::core::{
    http::{ApiError, Reply},
    identity::{self, Credential},
    storage::Database,
    sync,
};
use axum::http::HeaderMap;
use rusqlite::OptionalExtension;
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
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
        sync::check_generation(&headers, &device)?;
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
    storage::internal(db,|tx|{
        let mut stmt=tx.prepare("SELECT id,kind,version,deleted,data FROM mail_objects WHERE kind='operation' AND json_extract(data,'$.state')='in_flight'")?;
        let rows=stmt.query_map([],Snapshot::from_row)?.collect::<Result<Vec<_>,_>>()?;drop(stmt);
        for mut s in rows {let Some(Data::Operation(op))=&mut s.data else{continue;};op.state=OperationState::Unknown;op.error=Some("mail_execution_interrupted".into());let actor=op.actor_id.clone();let account=op.account_id.clone();s.version=s.version.checked_add(1).ok_or_else(ApiError::internal)?;
            effects::apply_effect(tx,&actor,Effect{id:effects::random_id()?,account_id:account,operation_id:Some(s.id.clone()),kind:"recovery".into(),updates:vec![s]})?;
        }Ok(())
    }).await.map_err(|_|"mail_recovery_failed".into())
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
    let token = secret[if account.provider == Provider::Graph {
        "access_token"
    } else {
        "token"
    }]
    .as_str()
    .ok_or_else(|| ProviderError::new("mail_authorization_required"))?;
    if matches!(op.action, Action::Sync {}) {
        match account.provider {
            Provider::Graph => graph_sync(db.clone(), op, &Graph::new(&config)?, token).await?,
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
        let data = op
            .frozen_draft
            .as_ref()
            .ok_or_else(|| ProviderError::new("mail_invalid_draft"))?;
        let (draft, source) = draft(db.clone(), data.clone()).await.map_err(local)?;
        match account.provider {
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
async fn graph_sync(
    db: Arc<Database>,
    op: &OperationData,
    graph: &Graph,
    token: &str,
) -> providers::Result<()> {
    let folders = graph.folders(token).await?;
    let observed = folders
        .iter()
        .map(|f| f.id.clone())
        .collect::<BTreeSet<_>>();
    mark_missing_folders(db.clone(), op, observed)
        .await
        .map_err(local)?;
    for folder in folders {
        let folder_id = folder.id.clone();
        ingestion::folder(
            db.clone(),
            op.actor_id.clone(),
            op.account_id.clone(),
            folder,
        )
        .await
        .map_err(local)?;
        let account = op.account_id.clone();
        let scope = format!("folder:{folder_id}");
        let scope_read = scope.clone();
        let cursor = storage::internal(db.clone(), move |tx| {
            Ok(tx
                .query_row(
                    "SELECT cursor_json FROM mail_cursors WHERE account_id=?1 AND scope=?2",
                    (account, scope_read),
                    |r| r.get::<_, String>(0),
                )
                .optional()?)
        })
        .await
        .map_err(local)?;
        let cursor = cursor
            .map(|s| serde_json::from_str::<serde_json::Value>(&s))
            .transpose()
            .map_err(|_| ProviderError::new("mail_invalid_cursor"))?;
        let (mut delta, reset) = match graph
            .delta(
                token,
                &folder_id,
                cursor.as_ref().and_then(|v| v["delta_link"].as_str()),
            )
            .await
        {
            Ok(delta) => (delta, false),
            Err(e) if e.code == "mail_delta_expired" => {
                (graph.delta(token, &folder_id, None).await?, true)
            }
            Err(e) => return Err(e),
        };
        if reset {
            let folder = storage::source_id("folder", &op.account_id, &folder_id);
            let account = op.account_id.clone();
            let observed = delta
                .messages
                .iter()
                .map(|m| m.id.clone())
                .collect::<BTreeSet<_>>();
            let absent=storage::internal(db.clone(),move|tx|{let mut stmt=tx.prepare("SELECT json_extract(data,'$.remote_id') FROM mail_objects WHERE kind='message' AND json_extract(data,'$.account_id')=?1 AND EXISTS(SELECT 1 FROM json_each(data,'$.folder_ids') WHERE value=?2)")?;Ok(stmt.query_map((account,folder),|r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?.into_iter().filter(|id|!observed.contains(id)).collect::<Vec<_>>())}).await.map_err(local)?;
            delta.removed.extend(absent);
            delta.removed.sort();
            delta.removed.dedup();
        }
        for metadata in delta.messages {
            match graph.message(token, &metadata.id).await {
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
                Err(e) => {
                    ingestion::incomplete(
                        db.clone(),
                        op.actor_id.clone(),
                        op.account_id.clone(),
                        metadata,
                        e.code,
                    )
                    .await
                    .map_err(local)?;
                    return Err(e);
                }
            }
        }
        // Delta removals may be moves. Resolve immutable identity before marking absent.
        for remote_id in delta.removed {
            match graph.message(token, &remote_id).await {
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
                        remote_id,
                    )
                    .await
                    .map_err(local)?;
                }
                Err(e) => return Err(e),
            }
        }
        let account = op.account_id.clone();
        let value = json!({"format":1,"folder_id":folder_id,"delta_link":delta.cursor}).to_string();
        storage::internal(db.clone(),move|tx|{tx.execute("INSERT INTO mail_cursors(account_id,scope,cursor_json) VALUES(?1,?2,?3) ON CONFLICT(account_id,scope) DO UPDATE SET cursor_json=excluded.cursor_json",(account,scope,value))?;Ok(())}).await.map_err(local)?;
    }
    confirm_observed(db, op).await.map_err(local)
}
async fn cloud_sync(
    db: Arc<Database>,
    op: &OperationData,
    a: &AccountData,
    cloud: &Cloud,
    token: &str,
) -> providers::Result<()> {
    let mailbox = cloud
        .sync(
            token,
            a.remote_id
                .as_deref()
                .ok_or_else(|| ProviderError::new("mail_account_not_ready"))?,
        )
        .await?;
    let mut seen = BTreeSet::new();
    for f in mailbox.folders {
        ingestion::folder(db.clone(), op.actor_id.clone(), op.account_id.clone(), f)
            .await
            .map_err(local)?;
    }
    for metadata in mailbox.messages {
        seen.insert(metadata.id.clone());
        match cloud.hydrate(token, &metadata).await {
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
            Err(e) => {
                ingestion::incomplete(
                    db.clone(),
                    op.actor_id.clone(),
                    op.account_id.clone(),
                    metadata,
                    e.code,
                )
                .await
                .map_err(local)?;
                return Err(e);
            }
        }
    }
    let account = op.account_id.clone();
    let missing = storage::internal(db.clone(), move |tx| {
        let mut s = tx.prepare(
            "SELECT remote_id FROM mail_remote_ids WHERE account_id=?1 AND kind='message'",
        )?;
        Ok(s.query_map([account], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .filter(|id| !seen.contains(id))
            .collect::<Vec<_>>())
    })
    .await
    .map_err(local)?;
    for remote in missing {
        ingestion::missing(
            db.clone(),
            op.actor_id.clone(),
            op.account_id.clone(),
            remote,
        )
        .await
        .map_err(local)?;
    }
    confirm_observed(db, op).await.map_err(local)
}
async fn mark_missing_folders(
    db: Arc<Database>,
    op: &OperationData,
    observed: BTreeSet<String>,
) -> Result<(), ApiError> {
    let account = op.account_id.clone();
    let actor = op.actor_id.clone();
    storage::internal(db,move|tx|{let mut stmt=tx.prepare("SELECT id,kind,version,deleted,data FROM mail_objects WHERE kind='folder' AND json_extract(data,'$.account_id')=?1")?;let folders=stmt.query_map([&account],Snapshot::from_row)?.collect::<Result<Vec<_>,_>>()?;drop(stmt);
        for mut s in folders{let Some(Data::Folder(d))=&mut s.data else{continue;};if !observed.contains(&d.remote_id)&&!d.remote_missing{d.remote_missing=true;s.version=s.version.checked_add(1).ok_or_else(ApiError::internal)?;effects::apply_effect(tx,&actor,Effect{id:effects::random_id()?,account_id:account.clone(),operation_id:None,kind:"source".into(),updates:vec![s]})?;}}
        Ok(())
    }).await
}
async fn confirm_observed(db: Arc<Database>, op: &OperationData) -> Result<(), ApiError> {
    let account = op.account_id.clone();
    storage::internal(db,move|tx|{let mut stmt=tx.prepare("SELECT id,kind,version,deleted,data FROM mail_objects WHERE kind='operation' AND json_extract(data,'$.account_id')=?1 AND json_extract(data,'$.state') IN ('accepted','unknown')")?;let rows=stmt.query_map([&account],Snapshot::from_row)?.collect::<Result<Vec<_>,_>>()?;drop(stmt);
        for mut s in rows {let Some(Data::Operation(d))=&mut s.data else{continue;};if !matches!(d.action,Action::Send{..}){continue;}
            let mut ids=d.remote_ids.clone();ids.extend(d.remote_draft_id.iter().cloned());let confirmed=ids.iter().any(|id|matches!(storage::load(tx,&storage::source_id("message",&account,id)),Ok(Some(Snapshot{data:Some(Data::Message(m)),..})) if !m.is_draft && !m.remote_missing && m.sent_at.is_some()));
            if confirmed {d.state=OperationState::Confirmed;d.phase="done".into();d.error=None;let actor=d.actor_id.clone();s.version=s.version.checked_add(1).ok_or_else(ApiError::internal)?;effects::apply_effect(tx,&actor,Effect{id:effects::random_id()?,account_id:account.clone(),operation_id:Some(s.id.clone()),kind:"source".into(),updates:vec![s]})?;}
        }Ok(())
    }).await
}
fn draft_mode<'a>(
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
async fn draft(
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
async fn graph_draft(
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
    ingestion::message(
        db.clone(),
        op.actor_id.clone(),
        op.account_id.clone(),
        remote,
    )
    .await
    .map_err(local)?;
    let account = op.account_id.clone();
    let linked = remote_id.clone();
    storage::internal(db.clone(),move|tx|{tx.execute("INSERT INTO mail_draft_links(draft_id,account_id,remote_id,draft_version,remote_revision) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(draft_id) DO UPDATE SET remote_id=excluded.remote_id,draft_version=excluded.draft_version,remote_revision=excluded.remote_revision",(draft_id,account,linked,version,revision))?;Ok(())}).await.map_err(local)?;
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
async fn source_action(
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
                    let mut remote = cloud
                        .hydrate(token, &remote)
                        .await
                        .map_err(ProviderError::uncertain)?;
                    remote.is_read = is_read;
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
