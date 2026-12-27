//! Agent endpoints (/probe/agent/*) using independent per-server credentials.

use super::{MAX_LONG_POLL_SECS, clean_text, sha256_bytes};
use crate::core::http::{ApiError, Reply};
use crate::modules::probe::{
    ingest::ingest_report_items_in_tx,
    runtime::{ProbeState, expire_stale_tasks},
};
use axum::{
    Json,
    extract::{
        Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::{HeaderMap, header::AUTHORIZATION},
};
use probe_core::{
    MAX_REPORT_BATCH_ITEMS, PendingTask, RegisterRequest, RegisterResponse, ReportBatch,
    TasksPollResponse, random_hex, unix_now_secs, valid_probe_id,
};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::json;
use std::{sync::Arc, time::Duration};
use subtle::ConstantTimeEq;
use tracing::error;

fn extract_agent_bearer(headers: &HeaderMap) -> Result<String, ApiError> {
    let mut vals = headers.get_all(AUTHORIZATION).iter();
    let Some(header) = vals.next() else {
        return Err(ApiError::unauthorized());
    };
    if vals.next().is_some() {
        return Err(ApiError::unauthorized());
    }
    let text = header.to_str().map_err(|_| ApiError::unauthorized())?;
    let (scheme, token) = text.split_once(' ').ok_or_else(ApiError::unauthorized)?;
    if !scheme.eq_ignore_ascii_case("Bearer") || !token.starts_with("phubp.") {
        return Err(ApiError::unauthorized());
    }
    Ok(token.to_owned())
}

async fn authenticate_agent(probe: &ProbeState, headers: &HeaderMap) -> Result<String, ApiError> {
    let token = extract_agent_bearer(headers)?;
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3
        || !valid_probe_id(parts[1])
        || parts[2].len() != 64
        || !parts[2]
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(ApiError::unauthorized());
    }
    let server_id = parts[1].to_owned();
    let token_hash = sha256_bytes(&token);
    let sid = server_id.clone();
    let probe_db = probe.require_db()?;

    let allowed = probe_db
        .call("authenticate probe agent", move |conn| {
            let row: Option<(Option<Vec<u8>>, i64, i64)> = conn
                .query_row(
                    "SELECT device_token_hash, revoked, enabled FROM servers WHERE id=?1 AND is_local=0",
                    [&sid],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let Some((Some(expected), revoked, enabled)) = row else {
                return Ok(false);
            };
            if revoked != 0 || enabled == 0 || expected.len() != 32 {
                return Ok(false);
            }
            Ok(bool::from(expected.as_slice().ct_eq(&token_hash)))
        })
        .await
        .map_err(|_| ApiError::internal())?;
    if !allowed {
        return Err(ApiError::unauthorized());
    }
    Ok(server_id)
}

fn map_json_rejection(rej: JsonRejection) -> ApiError {
    if rej.status() == axum::http::StatusCode::PAYLOAD_TOO_LARGE {
        ApiError::payload_too_large()
    } else {
        ApiError::bad_request("invalid_json")
    }
}

pub(super) async fn agent_register_handler(
    State(probe): State<Arc<ProbeState>>,
    body: Result<Json<RegisterRequest>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let Json(req) = body.map_err(map_json_rejection)?;
    if req.protocol_version != probe_core::PROBE_PROTOCOL_VERSION {
        return Err(ApiError::bad_request("unsupported_probe_protocol"));
    }
    if !valid_probe_id(&req.server_id) || req.server_id == "local-hub" {
        return Err(ApiError::bad_request("invalid_server_id"));
    }
    let install = req.enrollment_token.starts_with("phubi_");
    if !install && !req.enrollment_token.starts_with("phubr_") {
        return Err(ApiError::unauthorized());
    }
    let enroll_hash = sha256_bytes(&req.enrollment_token);
    let device_secret = random_hex(32).map_err(|_| ApiError::internal())?;
    let device_token = format!("phubp.{}.{}", req.server_id, device_secret);
    let device_hash = sha256_bytes(&device_token);
    let now = unix_now_secs();
    let sid = req.server_id.clone();
    let agent_ver = clean_text(Some(req.agent_version), 32);
    if req
        .static_info
        .as_ref()
        .is_some_and(|s| s.primary_nics.len() > 256)
    {
        return Err(ApiError::bad_request("invalid_static_info"));
    }
    let static_json = req
        .static_info
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|_| ApiError::bad_request("invalid_static_info"))?;

    let probe_db = probe.require_db()?;
    let cfg = probe_db
        .call("register probe agent", move |conn| {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let row: Option<(Option<Vec<u8>>, Option<i64>, i64)> = tx
                .query_row(
                    "SELECT CASE WHEN ?2 THEN install_hash ELSE enrollment_token_hash END,
                     CASE WHEN ?2 THEN install_expires_at ELSE enrollment_expires_at END, revoked
                     FROM servers WHERE id=?1 AND is_local=0 AND device_token_hash IS NULL",
                    params![sid, install],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let Some((Some(expected), Some(exp), revoked)) = row else {
                return Ok(None);
            };
            if revoked != 0
                || exp <= now
                || expected.len() != 32
                || !bool::from(expected.as_slice().ct_eq(&enroll_hash))
            {
                return Ok(None);
            }
            tx.execute(
                "UPDATE servers SET
                    install_hash=NULL, install_expires_at=NULL, enrollment_token_hash=NULL,
                    enrollment_expires_at=NULL,
                    device_token_hash=?2,
                    revoked=0,
                    agent_version=?3,
                    static_info_json=COALESCE(?4, static_info_json),
                    last_seen_at=?5,
                    updated_at=?5
                 WHERE id=?1",
                params![
                    &sid,
                    device_hash.as_slice(),
                    &agent_ver,
                    static_json.as_deref(),
                    now
                ],
            )?;
            let cfg = crate::modules::probe::storage::load_agent_config(&tx)?;
            tx.commit()?;
            Ok(Some(cfg))
        })
        .await
        .map_err(|_| ApiError::internal())?
        .ok_or_else(ApiError::unauthorized)?;

    let resp = RegisterResponse {
        protocol_version: probe_core::PROBE_PROTOCOL_VERSION,
        server_id: req.server_id,
        device_token,
        config: cfg,
        server_time: now,
    };
    Ok(Reply::ok(json!(resp)))
}

#[derive(Deserialize)]
pub(super) struct AgentReportQuery {
    #[serde(default)]
    config_version: Option<i64>,
}

async fn mark_tasks_dispatched_and_notify(
    probe: &ProbeState,
    probe_db: &crate::modules::probe::storage::ProbeDb,
    server_id: &str,
    pending_tasks: Vec<PendingTask>,
    now: i64,
) -> Result<Vec<PendingTask>, ApiError> {
    if pending_tasks.is_empty() {
        return Ok(pending_tasks);
    }
    let pending_ids: Vec<String> = pending_tasks.iter().map(|t| t.task_id.clone()).collect();
    let notify_ids = pending_ids.clone();
    let sid = server_id.to_owned();
    if probe_db
        .call("mark pending tasks dispatched", move |conn| {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let _ = expire_stale_tasks(&tx, now)?;
            for tid in &pending_ids {
                tx.execute(
                    "UPDATE probe_tasks SET state='dispatched', updated_at=?2 WHERE task_id=?1 AND server_id=?3 AND state='pending'",
                    params![tid, now, &sid],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
        .await.is_err()
    {
        error!(component="probe", "failed to mark pending tasks dispatched");
        probe.requeue_remote_tasks(server_id, pending_tasks);
        return Err(ApiError::internal());
    }
    for tid in &notify_ids {
        probe.notify_task(tid);
    }
    Ok(pending_tasks)
}

fn valid_item(i: &probe_core::ReportItem) -> bool {
    let pct = |v: f64| (0.0..=100.0).contains(&v);
    let nonnegative = |v: f64| v.is_finite() && v >= 0.;
    let disks =
        |ds: &[probe_core::DiskMount]| ds.len() <= 256 && ds.iter().all(|d| pct(d.usage_pct));
    let nics = |ns: &[probe_core::NicCounter]| {
        ns.len() <= 256
            && ns
                .iter()
                .all(|n| n.rx_bytes <= i64::MAX as u64 && n.tx_bytes <= i64::MAX as u64)
    };
    i.ts > 0
        && !i.report_id.is_empty()
        && i.report_id.len() <= 256
        && i.static_info
            .as_ref()
            .is_none_or(|s| s.primary_nics.len() <= 256)
        && i.metrics.as_ref().is_none_or(|m| {
            [m.cpu_pct, m.cpu_steal_pct, m.mem_used_pct, m.swap_used_pct]
                .into_iter()
                .all(pct)
                && [m.load1, m.load5, m.load15].into_iter().all(nonnegative)
                && m.disk_used_pct.is_none_or(pct)
                && m.disks.as_deref().is_none_or(disks)
                && nics(&m.nics)
        })
        && i.disk_sample
            .as_ref()
            .is_none_or(|d| pct(d.disk_used_pct) && disks(&d.disks))
        && i.traffic_sample.as_ref().is_none_or(|t| nics(&t.nics))
        && i.public_ips
            .as_ref()
            .and_then(|p| p.local_ipv6.as_ref())
            .is_none_or(|v| v.len() <= 256)
        && i.net_quality_round.as_ref().is_none_or(|r| {
            r.ts > 0
                && r.samples.len() <= 128
                && r.samples.iter().all(|s| {
                    matches!(s.ip_version, 4 | 6)
                        && s.received <= s.sent
                        && pct(s.loss_pct)
                        && [
                            s.min_ms,
                            s.avg_ms,
                            s.median_ms,
                            s.p95_ms,
                            s.max_ms,
                            s.jitter_ms,
                        ]
                        .into_iter()
                        .flatten()
                        .all(nonnegative)
                })
        })
        && i.service_checks.as_ref().is_none_or(|cs| {
            cs.len() <= 128
                && cs
                    .iter()
                    .all(|c| matches!(c.ip_version, 4 | 6) && c.checked_at > 0)
        })
        && i.speedtest_result.as_ref().is_none_or(|r| {
            [r.download_mbps, r.upload_mbps]
                .into_iter()
                .flatten()
                .all(nonnegative)
        })
}

pub(super) async fn agent_report_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    q: Result<Query<AgentReportQuery>, QueryRejection>,
    body: Result<Json<ReportBatch>, JsonRejection>,
) -> Result<Reply, ApiError> {
    if let Err(rej) = &body
        && rej.status() == axum::http::StatusCode::PAYLOAD_TOO_LARGE
    {
        return Err(ApiError::payload_too_large());
    }
    let authed_server_id = authenticate_agent(&probe, &headers).await?;
    let probe_db = probe.require_db()?;
    let Query(q) = q.map_err(|_| ApiError::bad_request("invalid_query"))?;
    if q.config_version.is_some_and(|v| v < 0) {
        return Err(ApiError::bad_request("invalid_query"));
    }
    let Json(batch) = body.map_err(map_json_rejection)?;
    if batch.server_id != authed_server_id {
        return Err(ApiError::unauthorized());
    }
    if batch.items.is_empty() || batch.items.iter().any(|i| !valid_item(i)) {
        return Err(ApiError::bad_request("invalid_report_item"));
    }
    if batch.items.len() > MAX_REPORT_BATCH_ITEMS {
        return Err(ApiError::bad_request("batch_too_large"));
    }
    if batch
        .items
        .iter()
        .filter_map(|item| item.public_ips.as_ref())
        .any(|obs| {
            [(false, &obs.ipv4), (true, &obs.ipv6)]
                .into_iter()
                .any(|(v6, value)| {
                    value.as_ref().is_some_and(|ip| {
                        !ip.parse()
                            .is_ok_and(|addr| probe_core::public_ip::valid_exit(addr, v6))
                    })
                })
        })
    {
        return Err(ApiError::bad_request("invalid_ip_family"));
    }
    let client_cfg_ver = q.config_version;
    let needs_tz = batch
        .items
        .iter()
        .any(|i| i.metrics.is_some() || i.traffic_sample.is_some());
    let tz = if needs_tz {
        Some(probe.hub_time_zone().await.map_err(|_| {
            error!(
                component = "probe",
                "cannot read hub time zone for agent report"
            );
            ApiError::internal()
        })?)
    } else {
        None
    };
    let agent_ver = clean_text(Some(batch.agent_version), 32);
    let items = batch.items;
    let sid = authed_server_id.clone();
    let cached_cfg = probe.cached_config();
    let now = unix_now_secs();
    let (pending_tasks, cancelled_task_ids) =
        probe.take_pending_and_cancelled_for_agent(&authed_server_id, now);
    let dispatch_ids: Vec<String> = pending_tasks.iter().map(|t| t.task_id.clone()).collect();
    let dispatch_ids_for_tx = dispatch_ids.clone();

    let mut outcome = match probe_db
        .call("ingest agent report batch", move |conn| {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let out = ingest_report_items_in_tx(
                &tx,
                &sid,
                &agent_ver,
                &items,
                tz,
                Some(&cached_cfg),
                client_cfg_ver,
            )?;
            if !dispatch_ids_for_tx.is_empty() {
                let _ = expire_stale_tasks(&tx, now)?;
                for tid in &dispatch_ids_for_tx {
                    tx.execute(
                        "UPDATE probe_tasks SET state='dispatched', updated_at=?2 WHERE task_id=?1 AND server_id=?3 AND state='pending'",
                        params![tid, now, &sid],
                    )?;
                }
            }
            tx.commit()?;
            Ok(out)
        })
        .await
    {
        Ok(out) => out,
        Err(_) => {
            error!(component="probe", "failed to ingest agent report batch");
            probe.requeue_remote_tasks(&authed_server_id, pending_tasks);
            return Err(ApiError::internal());
        }
    };

    for (ipv, ip) in outcome.changed_ips {
        probe.spawn_ip_refresh(authed_server_id.clone(), ipv, ip);
    }
    for tid in &outcome.updated_task_ids {
        probe.notify_task(tid);
    }
    for tid in &dispatch_ids {
        probe.notify_task(tid);
    }

    outcome.ack.pending_tasks = pending_tasks;
    outcome.ack.cancelled_task_ids = cancelled_task_ids;

    Ok(Reply::ok(json!(outcome.ack)))
}

#[derive(Deserialize)]
pub(super) struct AgentTasksQuery {
    #[serde(default)]
    config_version: Option<i64>,
    #[serde(default)]
    heartbeat: Option<u8>,
    #[serde(default)]
    wait: Option<u64>,
}

pub(super) async fn agent_tasks_handler(
    State(probe): State<Arc<ProbeState>>,
    headers: HeaderMap,
    q: Result<Query<AgentTasksQuery>, QueryRejection>,
    // Consume the body so DefaultBodyLimit also applies to GET.
    _body: axum::body::Bytes,
) -> Result<Reply, ApiError> {
    let authed_server_id = authenticate_agent(&probe, &headers).await?;
    let probe_db = probe.require_db()?;
    let Query(q) = q.map_err(|_| ApiError::bad_request("invalid_query"))?;
    if q.config_version.is_some_and(|v| v < 0) || !matches!(q.heartbeat, None | Some(0) | Some(1)) {
        return Err(ApiError::bad_request("invalid_query"));
    }
    let client_ver = q.config_version.unwrap_or(0);
    let is_heartbeat = q.heartbeat == Some(1);
    let wait_secs = q.wait.unwrap_or(0).min(MAX_LONG_POLL_SECS);
    let mut now = unix_now_secs();
    if is_heartbeat {
        let sid = authed_server_id.clone();
        probe_db
            .call("record agent heartbeat", move |conn| {
                conn.execute(
                    "UPDATE servers SET last_seen_at=?2, updated_at=?2 WHERE id=?1 AND is_local=0",
                    params![&sid, now],
                )
            })
            .await
            .map_err(|_| {
                error!(component = "probe", "failed to record agent heartbeat");
                ApiError::internal()
            })?;
    }

    let (my_gen, notifier) = probe.register_agent_waiter(&authed_server_id);
    let notified = notifier.notified();
    tokio::pin!(notified);
    notified.as_mut().enable();

    let mut current_ver = probe.cached_config_version();
    if wait_secs > 0
        && client_ver == current_ver
        && !probe.has_pending_or_cancelled(&authed_server_id, now)
        && !probe.is_shutting_down()
    {
        let mut shutdown_rx = probe.subscribe_shutdown();
        tokio::select! {
            _ = notified => {}
            _ = shutdown_rx.changed() => {}
            _ = tokio::time::sleep(Duration::from_secs(wait_secs)) => {}
        }
        now = unix_now_secs();
        current_ver = probe.cached_config_version();
    }

    // If a newer poll replaced this connection while waiting, never steal its pending tasks.
    if !probe.is_current_agent_waiter(&authed_server_id, my_gen) {
        return Ok(Reply::ok(json!(TasksPollResponse {
            config_version: current_ver,
            config: None,
            pending_tasks: Vec::new(),
            cancelled_task_ids: Vec::new(),
            server_time: now,
        })));
    }

    let config = if client_ver != current_ver {
        Some(probe.cached_config())
    } else {
        None
    };

    let (pending_tasks, cancelled_task_ids) =
        probe.take_pending_and_cancelled_for_agent(&authed_server_id, now);
    let pending_tasks =
        mark_tasks_dispatched_and_notify(&probe, &probe_db, &authed_server_id, pending_tasks, now)
            .await?;

    let resp = TasksPollResponse {
        config_version: current_ver,
        config,
        pending_tasks,
        cancelled_task_ids,
        server_time: now,
    };
    Ok(Reply::ok(json!(resp)))
}

#[test]
fn invalid_report_arrays_and_numbers() {
    let mut item = crate::modules::probe::runtime::empty_report_item("boot", 1);
    let mut disk = probe_core::DiskSample {
        disk_total_bytes: 1,
        disk_used_bytes: 0,
        disk_avail_bytes: 1,
        disk_used_pct: 0.,
        disks: vec![],
    };
    for v in [f64::NAN, f64::INFINITY, -1., 100.1] {
        disk.disk_used_pct = v;
        item.disk_sample = Some(disk.clone());
        assert!(!valid_item(&item));
    }
    item.disk_sample = None;
    item.traffic_sample = Some(probe_core::TrafficSample {
        nics: vec![
            probe_core::NicCounter {
                name: "nic".into(),
                rx_bytes: 1,
                tx_bytes: 1
            };
            257
        ],
        net_rx_bytes_total: 1,
        net_tx_bytes_total: 1,
    });
    assert!(!valid_item(&item));
    item.traffic_sample.as_mut().unwrap().nics.pop();
    assert!(valid_item(&item));
}
