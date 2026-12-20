//! Owner HTTP endpoints for manual tasks, long-poll task/IP status, cancel, and IP refresh.

use super::{MAX_LONG_POLL_SECS, verify_owner, verify_owner_with_tz};
use crate::core::http::{ApiError, Reply};
use crate::modules::probe::{
    ingest::ingest_report_items_in_tx,
    queries,
    runtime::{ProbeState, empty_report_item, expire_stale_tasks},
};
use axum::{
    Json,
    extract::{
        Path, Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::HeaderMap,
};
use probe_core::{
    AGENT_VERSION, PendingTask, SpeedtestPreset, TaskState, TaskType, TaskUpdate, random_hex,
    services::find_service, unix_now_secs, valid_probe_id,
};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::json;
use std::{sync::Arc, time::Duration};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TriggerTaskRequest {
    task: String,
    #[serde(default)]
    service_id: Option<String>,
    #[serde(default)]
    ip_version: Option<u8>,
    #[serde(default)]
    preset: Option<String>,
    #[serde(default)]
    confirm_traffic: bool,
}

pub(super) async fn trigger_task_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Result<Json<TriggerTaskRequest>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let tz = verify_owner_with_tz(&probe, &headers).await?;
    if !valid_probe_id(&id) {
        return Err(ApiError::bad_request("invalid_server_id"));
    }
    let Json(input) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
    let task_type = match input.task.as_str() {
        "collect_metrics" => TaskType::CollectMetrics,
        "net_quality" => TaskType::NetQuality,
        "public_ip" => TaskType::PublicIp,
        "service_check" => {
            if let Some(ref sid) = input.service_id
                && find_service(sid).is_none()
            {
                return Err(ApiError::bad_request("unknown_service_id"));
            }
            if let Some(v) = input.ip_version
                && v != 4
                && v != 6
            {
                return Err(ApiError::bad_request("invalid_ip_version"));
            }
            TaskType::ServiceCheck {
                service_id: input.service_id,
                ip_version: input.ip_version,
            }
        }
        "speedtest" => {
            if !input.confirm_traffic {
                return Err(ApiError::bad_request("speedtest_confirmation_required"));
            }
            let preset = match input.preset.as_deref().unwrap_or("small") {
                "small" => SpeedtestPreset::Small,
                "medium" => SpeedtestPreset::Medium,
                _ => return Err(ApiError::bad_request("invalid_speedtest_preset")),
            };
            TaskType::Speedtest { preset }
        }
        _ => return Err(ApiError::bad_request("unknown_task_type")),
    };

    let probe_db = probe.require_db()?;
    let task_id = format!("t-{}", random_hex(8).map_err(|_| ApiError::internal())?);
    let now = unix_now_secs();
    let task_json = serde_json::to_string(&task_type).map_err(|_| ApiError::internal())?;

    // Local resource collection completes synchronously inside the POST so the UI updates immediately.
    if id == "local-hub" && matches!(task_type, TaskType::CollectMetrics) {
        let cfg = probe.cached_config();
        let metrics = probe
            .sample_local_metrics(cfg.nic_filter.as_deref(), true, true)
            .await;
        let mut item = empty_report_item(&probe.local_boot_id(), unix_now_secs());
        item.static_info = probe.take_local_static_info();
        item.metrics = Some(metrics);
        item.task_update = Some(TaskUpdate {
            task_id: task_id.clone(),
            state: TaskState::Completed,
            message: None,
        });
        let tid = task_id.clone();
        let tj = task_json;
        let outcome = probe_db
            .call("collect local metrics synchronously", move |conn| {
                let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM servers WHERE id='local-hub')",
                    [],
                    |r| r.get(0),
                )?;
                if !exists {
                    return Ok(None);
                }
                tx.execute(
                    "INSERT INTO probe_tasks(task_id, server_id, task_json, state, created_at, updated_at)
                     VALUES(?1, 'local-hub', ?2, 'running', ?3, ?3)",
                    params![&tid, &tj, now],
                )?;
                let items = [item];
                let out = ingest_report_items_in_tx(
                    &tx,
                    "local-hub",
                    AGENT_VERSION,
                    &items,
                    Some(tz),
                    Some(&cfg),
                    None,
                )?;
                tx.commit()?;
                Ok(Some(out))
            })
            .await
            .map_err(|_| ApiError::internal())?
            .ok_or_else(|| ApiError::not_found("server_not_found"))?;
        probe.notify_task(&task_id);
        return Ok(Reply::ok(json!({
            "task_id": task_id,
            "server_id": id,
            "state": "completed",
            "result": outcome.last_task_result,
        })));
    }

    let sid = id.clone();
    let is_speedtest = matches!(task_type, TaskType::Speedtest { .. });
    let tid = task_id.clone();

    let enqueue_res = probe_db
        .call("enqueue probe task atomically", move |conn| {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let _ = expire_stale_tasks(&tx, now)?;
            let is_local: Option<bool> = tx
                .query_row("SELECT is_local!=0 FROM servers WHERE id=?1", [&sid], |r| {
                    r.get(0)
                })
                .optional()?;
            let Some(is_local) = is_local else {
                return Ok(Err("not_found"));
            };
            if is_speedtest {
                let active_count: i64 = tx.query_row(
                    "SELECT COUNT(*) FROM probe_tasks
                     WHERE server_id=?1 AND state IN ('pending','dispatched','running')
                       AND task_json LIKE '%\"type\":\"speedtest\"%'",
                    [&sid],
                    |r| r.get(0),
                )?;
                if active_count > 0 {
                    return Ok(Err("speedtest_already_running"));
                }
            }
            let initial_state = if is_local { "running" } else { "pending" };
            tx.execute(
                "INSERT INTO probe_tasks(task_id, server_id, task_json, state, created_at, updated_at)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?5)",
                params![&tid, &sid, &task_json, initial_state, now],
            )?;
            tx.commit()?;
            Ok(Ok((is_local, initial_state)))
        })
        .await
        .map_err(|_| ApiError::internal())?;

    let (is_local, initial_state) = match enqueue_res {
        Ok(v) => v,
        Err("not_found") => return Err(ApiError::not_found("server_not_found")),
        Err("speedtest_already_running") => {
            return Err(ApiError::conflict("speedtest_already_running"));
        }
        Err(_) => return Err(ApiError::internal()),
    };

    if is_local {
        probe.spawn_local_task(task_id.clone(), task_type);
    } else {
        probe.enqueue_remote_task(
            &id,
            PendingTask {
                task_id: task_id.clone(),
                task: task_type,
                created_at: now,
            },
        );
    }

    Ok(Reply::ok(json!({
        "task_id": task_id,
        "server_id": id,
        "state": initial_state,
    })))
}

#[derive(Deserialize)]
pub(super) struct TaskStatusQuery {
    #[serde(default)]
    wait: Option<u64>,
    #[serde(default)]
    since_state: Option<String>,
}

async fn read_task_status_row(
    probe_db: &crate::modules::probe::storage::ProbeDb,
    server_id: &str,
    task_id: &str,
    expire: bool,
) -> Result<Option<(String, serde_json::Value)>, ApiError> {
    let sid = server_id.to_owned();
    let tid = task_id.to_owned();
    let now = unix_now_secs();
    probe_db
        .call("read manual task", move |conn| {
            if expire {
                let _ = expire_stale_tasks(conn, now)?;
            }
            conn.query_row(
                "SELECT state, message, result_json FROM probe_tasks WHERE server_id=?1 AND task_id=?2",
                params![&sid, &tid],
                |row| {
                    let st: String = row.get(0)?;
                    let result = row
                        .get::<_, Option<String>>(2)?
                        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok());
                    Ok((
                        st.clone(),
                        json!({
                            "server_id": sid,
                            "task_id": tid,
                            "state": st,
                            "message": row.get::<_, Option<String>>(1)?,
                            "result": result
                        }),
                    ))
                },
            )
            .optional()
        })
        .await
        .map_err(|_| ApiError::internal())
}

pub(super) async fn task_status_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    Path((id, tid)): Path<(String, String)>,
    q: Result<Query<TaskStatusQuery>, QueryRejection>,
) -> Result<Reply, ApiError> {
    verify_owner(&probe, &headers).await?;
    if !valid_probe_id(&id) || !valid_probe_id(&tid) {
        return Err(ApiError::bad_request("invalid_id"));
    }
    let Query(q) = q.map_err(|_| ApiError::bad_request("invalid_query"))?;
    let wait_secs = q.wait.unwrap_or(0).min(MAX_LONG_POLL_SECS);
    let since_state = q.since_state;
    let probe_db = probe.require_db()?;
    let mut rx = probe.subscribe_task_events();
    let mut shutdown_rx = probe.subscribe_shutdown();

    let (mut cur_state, mut body) = read_task_status_row(&probe_db, &id, &tid, false)
        .await?
        .ok_or_else(|| ApiError::not_found("task_not_found"))?;

    let is_active = |st: &str| matches!(st, "pending" | "dispatched" | "running");
    if wait_secs > 0
        && is_active(&cur_state)
        && since_state.as_deref().is_none_or(|s| s == cur_state)
        && !probe.is_shutting_down()
    {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(wait_secs);
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            tokio::select! {
                _ = shutdown_rx.changed() => break,
                _ = tokio::time::sleep(remaining) => break,
                ev = rx.recv() => {
                    match ev {
                        Ok(changed_id) if changed_id == tid => {
                            if let Some((next_state, next_body)) = read_task_status_row(&probe_db, &id, &tid, false).await? {
                                cur_state = next_state;
                                body = next_body;
                            }
                            break;
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                            if let Some((next_state, next_body)) = read_task_status_row(&probe_db, &id, &tid, false).await?
                                && (!is_active(&next_state) || since_state.as_deref().is_some_and(|s| s != next_state))
                            {
                                cur_state = next_state;
                                body = next_body;
                                break;
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                        _ => {}
                    }
                }
            }
        }
        if is_active(&cur_state)
            && let Some((_, refreshed)) = read_task_status_row(&probe_db, &id, &tid, true).await?
        {
            body = refreshed;
        }
    }
    Ok(Reply::ok(body))
}

#[derive(Deserialize)]
pub(super) struct IpStatusQuery {
    #[serde(default)]
    wait: Option<u64>,
    #[serde(default)]
    after: Option<i64>,
    #[serde(default)]
    families: Option<String>,
}

fn ip_families_settled(
    rows: &[serde_json::Value],
    inflight: &[u8],
    target_families: &[u8],
    after: i64,
) -> bool {
    target_families.iter().all(|fam| {
        !inflight.contains(fam)
            || rows.iter().any(|r| {
                r["ip_version"].as_u64() == Some(*fam as u64)
                    && r["snapshot_id"].as_i64().unwrap_or(0) > after
            })
    })
}

fn parse_ip_families(raw: Option<&str>) -> Result<Vec<u8>, ApiError> {
    let Some(raw) = raw else {
        return Ok(Vec::new());
    };
    if raw.trim().is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for token in raw.split(',') {
        match token.trim() {
            "4" => out.push(4),
            "6" => out.push(6),
            _ => return Err(ApiError::bad_request("invalid_query")),
        }
    }
    Ok(out)
}

pub(super) async fn ip_status_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    q: Result<Query<IpStatusQuery>, QueryRejection>,
) -> Result<Reply, ApiError> {
    verify_owner(&probe, &headers).await?;
    if !valid_probe_id(&id) {
        return Err(ApiError::bad_request("invalid_id"));
    }
    let Query(q) = q.map_err(|_| ApiError::bad_request("invalid_query"))?;
    let wait_secs = q.wait.unwrap_or(0).min(MAX_LONG_POLL_SECS);
    let after = q.after.unwrap_or(0);
    if after < 0 {
        return Err(ApiError::bad_request("invalid_query"));
    }
    let target_families = parse_ip_families(q.families.as_deref())?;
    let probe_db = probe.require_db()?;
    let mut rx = probe.subscribe_ip_events();
    let mut shutdown_rx = probe.subscribe_shutdown();

    let read_rows = |sid: &str| {
        let probe_db = Arc::clone(&probe_db);
        let s = sid.to_owned();
        async move {
            probe_db
                .call("read IP results", move |conn| queries::ip_rows(conn, &s))
                .await
                .map_err(|_| ApiError::internal())
        }
    };

    let mut quality = read_rows(&id).await?;
    let mut inflight = probe.inflight_ip_families(&id);
    if wait_secs > 0
        && !target_families.is_empty()
        && !ip_families_settled(&quality, &inflight, &target_families, after)
        && !probe.is_shutting_down()
    {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(wait_secs);
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            tokio::select! {
                _ = shutdown_rx.changed() => break,
                _ = tokio::time::sleep(remaining) => break,
                ev = rx.recv() => {
                    match ev {
                        Ok(changed_sid) if changed_sid == id => {
                            quality = read_rows(&id).await?;
                            inflight = probe.inflight_ip_families(&id);
                            if ip_families_settled(&quality, &inflight, &target_families, after) {
                                break;
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                            quality = read_rows(&id).await?;
                            inflight = probe.inflight_ip_families(&id);
                            if ip_families_settled(&quality, &inflight, &target_families, after) {
                                break;
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                        _ => {}
                    }
                }
            }
        }
    }
    Ok(Reply::ok(json!({
        "current": quality,
        "inflight_families": inflight,
    })))
}

pub(super) async fn cancel_task_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    Path((id, task_id)): Path<(String, String)>,
) -> Result<Reply, ApiError> {
    verify_owner(&probe, &headers).await?;
    if !valid_probe_id(&id) || !valid_probe_id(&task_id) {
        return Err(ApiError::bad_request("invalid_id"));
    }
    let now = unix_now_secs();
    let sid = id.clone();
    let tid = task_id.clone();
    let probe_db = probe.require_db()?;
    probe_db
        .call("cancel probe task", move |conn| {
            conn.execute(
                "UPDATE probe_tasks SET state='cancelled', updated_at=?3 WHERE task_id=?1 AND server_id=?2 AND state IN ('pending','dispatched','running')",
                params![&tid, &sid, now],
            )
        })
        .await
        .map_err(|_| ApiError::internal())?;
    probe.cancel_task(&id, &task_id);
    Ok(Reply::ok(json!({ "cancelled": true, "task_id": task_id })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RefreshIpRequest {
    #[serde(default)]
    ip_version: Option<u8>,
}

pub(super) async fn refresh_ip_quality_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Result<Json<RefreshIpRequest>, JsonRejection>,
) -> Result<Reply, ApiError> {
    verify_owner(&probe, &headers).await?;
    if !valid_probe_id(&id) {
        return Err(ApiError::bad_request("invalid_server_id"));
    }
    let req_v = body
        .map_err(|_| ApiError::bad_request("invalid_json"))?
        .0
        .ip_version;
    if req_v.is_some_and(|v| v != 4 && v != 6) {
        return Err(ApiError::bad_request("invalid_ip_version"));
    }
    let sid = id.clone();
    let probe_db = probe.require_db()?;
    let ips: Option<(Option<String>, Option<String>, i64)> = probe_db
        .call("load server ips for refresh", move |conn| {
            conn.query_row(
                "SELECT CASE WHEN ipv4_error IS NULL THEN ipv4 END,
                        CASE WHEN ipv6_error IS NULL THEN ipv6 END,
                        (SELECT COALESCE(MAX(id),0) FROM ip_quality_snapshots
                         WHERE server_id=?1 AND is_current=1)
                 FROM servers WHERE id=?1",
                [&sid],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
        })
        .await
        .map_err(|_| ApiError::internal())?;
    let Some((v4, v6, after)) = ips else {
        return Err(ApiError::not_found("server_not_found"));
    };

    let addresses = json!({"4":v4,"6":v6});
    let mut started = Vec::new();
    if req_v.is_none_or(|v| v == 4)
        && let Some(ip) = v4
        && probe.spawn_ip_refresh(id.clone(), 4, ip)
    {
        started.push(4);
    }
    if req_v.is_none_or(|v| v == 6)
        && let Some(ip) = v6
        && probe.spawn_ip_refresh(id.clone(), 6, ip)
    {
        started.push(6);
    }
    Ok(Reply::ok(json!({
        "started_families": started,
        "inflight_families": probe.inflight_ip_families(&id).into_iter().filter(|v| req_v.is_none_or(|wanted| wanted == *v)).collect::<Vec<_>>(),
        "addresses": addresses,
        "after": after,
    })))
}
