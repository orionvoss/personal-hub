//! Probe background runtime: local VPS self-collection, staggered IP quality checks,
//! periodic rollups/retention, stale task expiration, and zero-DB-hit pending task cache.

use super::{
    ingest::ingest_report_items,
    ip_quality::{IpRefreshScope, refresh_server_ip_quality},
    secrets::ProbeSecrets,
    storage::{ProbeDb, ensure_local_server, load_agent_config, rollup_and_prune},
};
use crate::core::{dates, http::ApiError, storage::Database};
use chrono_tz::Tz;
use probe_core::{
    AGENT_VERSION, PendingTask, ReportItem, TaskState, TaskType, TaskUpdate, loopback_test_enabled,
    net_quality::run_net_quality_round,
    public_ip::detect_public_ips,
    random_hex,
    services::run_service_checks,
    speedtest::run_manual_speedtest,
    sysinfo::{
        CpuSampler, collect_disk_sample, collect_resource_metrics, collect_static_info,
        collect_traffic_sample, read_boot_id,
    },
    unix_now_secs,
};
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, watch};
use tracing::{info, warn};

pub(crate) struct LocalTaskCommand {
    pub(crate) task_id: String,
    pub(crate) task: TaskType,
}

#[derive(Default)]
struct TaskCache {
    config_version: i64,
    pending_by_server: HashMap<String, Vec<PendingTask>>,
    cancelled_by_server: HashMap<String, HashSet<String>>,
}

pub(crate) struct ProbeState {
    probe_db: Mutex<Result<Arc<ProbeDb>, &'static str>>,
    pub(crate) main_db: Arc<Database>,
    pub(crate) secrets: Result<Arc<ProbeSecrets>, &'static str>,
    task_cache: Mutex<TaskCache>,
    config_watch: watch::Sender<i64>,
    local_tx: Mutex<Option<mpsc::Sender<LocalTaskCommand>>>,
    local_speedtest_cancel: Mutex<Option<(String, watch::Sender<bool>)>>,
    ip_inflight: Arc<Mutex<HashSet<(String, u8)>>>,
}

impl ProbeState {
    pub(crate) fn new(
        probe_db: Arc<ProbeDb>,
        main_db: Arc<Database>,
        secrets: Result<Arc<ProbeSecrets>, &'static str>,
    ) -> Self {
        let (config_watch, _) = watch::channel(1i64);
        Self {
            probe_db: Mutex::new(Ok(probe_db)),
            main_db,
            secrets,
            task_cache: Mutex::new(TaskCache::default()),
            config_watch,
            local_tx: Mutex::new(None),
            local_speedtest_cancel: Mutex::new(None),
            ip_inflight: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    pub(crate) fn degraded(main_db: Arc<Database>, db_error: &'static str) -> Self {
        let (config_watch, _) = watch::channel(1i64);
        Self {
            probe_db: Mutex::new(Err(db_error)),
            main_db,
            secrets: Err("probe_db_unavailable"),
            task_cache: Mutex::new(TaskCache::default()),
            config_watch,
            local_tx: Mutex::new(None),
            local_speedtest_cancel: Mutex::new(None),
            ip_inflight: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    pub(crate) fn mark_db_unavailable(&self, db_error: &'static str) {
        if let Ok(mut g) = self.probe_db.lock() {
            *g = Err(db_error);
        }
    }

    pub(crate) fn require_db(&self) -> Result<Arc<ProbeDb>, ApiError> {
        match self.probe_db.lock() {
            Ok(g) => match &*g {
                Ok(db) => Ok(Arc::clone(db)),
                Err(code) => Err(ApiError::service_unavailable(code)),
            },
            Err(_) => Err(ApiError::service_unavailable("probe_db_unavailable")),
        }
    }

    pub(crate) fn db_opt(&self) -> Option<Arc<ProbeDb>> {
        self.probe_db
            .lock()
            .ok()
            .and_then(|g| g.as_ref().ok().cloned())
    }

    pub(crate) fn secrets_opt(&self) -> Option<&ProbeSecrets> {
        self.secrets.as_deref().ok()
    }

    pub(crate) fn key_error(&self) -> Option<&'static str> {
        self.secrets.as_ref().err().copied()
    }

    pub(crate) fn subscribe_config(&self) -> watch::Receiver<i64> {
        self.config_watch.subscribe()
    }

    pub(crate) async fn hub_time_zone(&self) -> Tz {
        self.main_db
            .call("read hub time zone for probe", |conn| {
                let tx = conn.unchecked_transaction()?;
                let zone = dates::hub_zone(&tx).unwrap_or(chrono_tz::Asia::Hong_Kong);
                Ok(zone)
            })
            .await
            .unwrap_or(chrono_tz::Asia::Hong_Kong)
    }

    pub(crate) fn notify_config_version(&self, version: i64) {
        if let Ok(mut cache) = self.task_cache.lock() {
            cache.config_version = version;
        }
        let _ = self.config_watch.send(version);
    }

    pub(crate) fn cached_config_version(&self) -> i64 {
        self.task_cache
            .lock()
            .map(|c| c.config_version)
            .unwrap_or(1)
    }

    pub(crate) fn enqueue_remote_task(&self, server_id: &str, pending: PendingTask) {
        if let Ok(mut cache) = self.task_cache.lock() {
            cache
                .pending_by_server
                .entry(server_id.to_owned())
                .or_default()
                .push(pending);
        }
    }

    pub(crate) fn take_pending_for_agent(
        &self,
        server_id: &str,
        now: i64,
    ) -> (Vec<PendingTask>, Vec<String>) {
        let Ok(mut cache) = self.task_cache.lock() else {
            return (Vec::new(), Vec::new());
        };
        let (st_pend_ttl, _, other_pend_ttl, _) = task_ttls();
        let pending = cache
            .pending_by_server
            .remove(server_id)
            .unwrap_or_default()
            .into_iter()
            .filter(|t| {
                let ttl = if matches!(t.task, TaskType::Speedtest { .. }) {
                    st_pend_ttl
                } else {
                    other_pend_ttl
                };
                now.saturating_sub(t.created_at) <= ttl
            })
            .collect();
        let cancelled = cache
            .cancelled_by_server
            .remove(server_id)
            .map(|s| s.into_iter().collect())
            .unwrap_or_default();
        (pending, cancelled)
    }

    pub(crate) fn purge_expired_pending(&self, now: i64) {
        let (st_pend_ttl, _, other_pend_ttl, _) = task_ttls();
        if let Ok(mut cache) = self.task_cache.lock() {
            cache.pending_by_server.retain(|_, list| {
                list.retain(|t| {
                    let ttl = if matches!(t.task, TaskType::Speedtest { .. }) {
                        st_pend_ttl
                    } else {
                        other_pend_ttl
                    };
                    now.saturating_sub(t.created_at) <= ttl
                });
                !list.is_empty()
            });
        }
    }

    pub(crate) fn clear_server_cache(&self, server_id: &str) {
        if let Ok(mut cache) = self.task_cache.lock() {
            cache.pending_by_server.remove(server_id);
            cache.cancelled_by_server.remove(server_id);
        }
    }

    pub(crate) fn cancel_task(&self, server_id: &str, task_id: &str) {
        if server_id == "local-hub" {
            if let Ok(guard) = self.local_speedtest_cancel.lock()
                && let Some((active_id, tx)) = guard.as_ref()
                && active_id == task_id
            {
                let _ = tx.send(true);
            }
            return;
        }
        if let Ok(mut cache) = self.task_cache.lock() {
            if let Some(list) = cache.pending_by_server.get_mut(server_id) {
                list.retain(|t| t.task_id != task_id);
            }
            cache
                .cancelled_by_server
                .entry(server_id.to_owned())
                .or_default()
                .insert(task_id.to_owned());
        }
    }

    pub(crate) async fn enqueue_local_task(&self, task_id: String, task: TaskType) -> bool {
        let sender = self.local_tx.lock().ok().and_then(|g| g.clone());
        if let Some(tx) = sender {
            tx.send(LocalTaskCommand { task_id, task }).await.is_ok()
        } else {
            false
        }
    }

    /// Spawn an async IP quality refresh for `(server_id, ip_version, ip, scope)` with single-flight protection.
    pub(crate) fn spawn_ip_refresh(
        self: &Arc<Self>,
        server_id: String,
        ip_version: u8,
        ip: String,
        scope: IpRefreshScope,
    ) -> bool {
        let Some(probe_db) = self.db_opt() else {
            return false;
        };
        let key = (server_id.clone(), ip_version);
        {
            let Ok(mut set) = self.ip_inflight.lock() else {
                return false;
            };
            if !set.insert(key.clone()) {
                return false;
            }
        }
        let state = Arc::clone(self);
        tokio::spawn(async move {
            let res = refresh_server_ip_quality(
                &probe_db,
                state.secrets_opt(),
                &server_id,
                ip_version,
                &ip,
                scope,
            )
            .await;
            if let Err(err) = res {
                warn!(server_id = %server_id, ip_version, error = %err, "ip quality lookup failed");
            }
            if let Ok(mut set) = state.ip_inflight.lock() {
                set.remove(&key);
            }
        });
        true
    }
}

pub(crate) fn task_ttls() -> (i64, i64, i64, i64) {
    if loopback_test_enabled()
        && let Ok(raw) = std::env::var("PERSONAL_HUB_PROBE_TASK_TIMEOUT_SECS")
        && let Ok(secs) = raw.parse::<i64>()
        && (1..=3600).contains(&secs)
    {
        return (secs, secs, secs, secs);
    }
    // (speedtest_pending, speedtest_inflight, other_pending, other_inflight)
    (120, 90, 300, 300)
}

/// Fail stale pending/dispatched/running tasks so disconnected agents or lost responses
/// never leave tasks permanently stuck or replay old high-traffic speedtests.
pub(crate) fn expire_stale_tasks(conn: &Connection, now: i64) -> rusqlite::Result<usize> {
    let (st_pend_ttl, st_run_ttl, other_pend_ttl, other_run_ttl) = task_ttls();
    let mut changed = 0usize;
    changed += conn.execute(
        "UPDATE probe_tasks SET state='failed', message='任务超时未下发（Agent 离线或未响应）', updated_at=?1
         WHERE state='pending' AND task_json LIKE '%\"type\":\"speedtest\"%' AND created_at < ?2",
        params![now, now - st_pend_ttl],
    )?;
    changed += conn.execute(
        "UPDATE probe_tasks SET state='failed', message='测速响应超时（可能已断线或网络中断）', updated_at=?1
         WHERE state IN ('dispatched','running') AND task_json LIKE '%\"type\":\"speedtest\"%' AND updated_at < ?2",
        params![now, now - st_run_ttl],
    )?;
    changed += conn.execute(
        "UPDATE probe_tasks SET state='failed', message='等待下发超时', updated_at=?1
         WHERE state='pending' AND task_json NOT LIKE '%\"type\":\"speedtest\"%' AND created_at < ?2",
        params![now, now - other_pend_ttl],
    )?;
    changed += conn.execute(
        "UPDATE probe_tasks SET state='failed', message='执行结果超时未回报', updated_at=?1
         WHERE state IN ('dispatched','running') AND task_json NOT LIKE '%\"type\":\"speedtest\"%' AND updated_at < ?2",
        params![now, now - other_run_ttl],
    )?;
    Ok(changed)
}

pub(crate) struct ProbeRuntime {
    shutdown_tx: watch::Sender<bool>,
    handles: Vec<tokio::task::JoinHandle<()>>,
}

impl ProbeRuntime {
    pub(crate) async fn start(state: Arc<ProbeState>) -> Result<Self, String> {
        let probe_db = state
            .db_opt()
            .ok_or_else(|| "probe database unavailable".to_owned())?;
        let now = unix_now_secs();
        let (cfg_ver, pending_rows) = probe_db
            .call("initialize probe runtime state", move |conn| {
                ensure_local_server(conn)?;
                // Reset in-flight tasks from before restart and abort un-started speedtests.
                conn.execute(
                    "UPDATE probe_tasks SET state='failed', message='主服务器重启，任务状态已重置', updated_at=?1
                     WHERE state IN ('dispatched','running')",
                    [now],
                )?;
                conn.execute(
                    "UPDATE probe_tasks SET state='failed', message='主服务器重启，已中止待执行测速以防重复消耗流量', updated_at=?1
                     WHERE state='pending' AND task_json LIKE '%\"type\":\"speedtest\"%'",
                    [now],
                )?;
                let _ = expire_stale_tasks(conn, now)?;
                let cfg = load_agent_config(conn)?;
                let mut stmt = conn.prepare(
                    "SELECT task_id, server_id, task_json, created_at FROM probe_tasks
                     WHERE state='pending' AND task_json NOT LIKE '%\"type\":\"speedtest\"%'
                     ORDER BY created_at ASC",
                )?;
                let rows = stmt
                    .query_map([], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, i64>(3)?,
                        ))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok((cfg.config_version, rows))
            })
            .await?;

        state.notify_config_version(cfg_ver);
        for (task_id, server_id, task_json, created_at) in pending_rows {
            if server_id != "local-hub"
                && let Ok(task) = serde_json::from_str::<TaskType>(&task_json)
            {
                state.enqueue_remote_task(
                    &server_id,
                    PendingTask {
                        task_id,
                        task,
                        created_at,
                    },
                );
            }
        }

        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let (local_tx, local_rx) = mpsc::channel::<LocalTaskCommand>(16);
        if let Ok(mut g) = state.local_tx.lock() {
            *g = Some(local_tx);
        }

        let mut handles = Vec::new();
        let st_maint = Arc::clone(&state);
        let rx_maint = shutdown_rx.clone();
        handles.push(tokio::spawn(maintenance_loop(st_maint, rx_maint)));

        let auto_disabled =
            std::env::var_os("PERSONAL_HUB_PROBE_DISABLE_AUTO").is_some_and(|v| v == "1");
        if !auto_disabled {
            let st_local = Arc::clone(&state);
            let rx_local = shutdown_rx.clone();
            handles.push(tokio::spawn(local_collector_loop(
                st_local, local_rx, rx_local,
            )));

            let st_ip = Arc::clone(&state);
            let rx_ip = shutdown_rx.clone();
            handles.push(tokio::spawn(ip_scheduler_loop(st_ip, rx_ip)));
        } else {
            // Still handle manual local tasks cleanly if triggered during tests.
            let st_local = Arc::clone(&state);
            let rx_local = shutdown_rx.clone();
            handles.push(tokio::spawn(local_manual_only_loop(
                st_local, local_rx, rx_local,
            )));
        }

        info!("probe runtime started");
        Ok(Self {
            shutdown_tx,
            handles,
        })
    }

    pub(crate) async fn shutdown(self) {
        let _ = self.shutdown_tx.send(true);
        for handle in self.handles {
            let _ = tokio::time::timeout(Duration::from_secs(5), handle).await;
        }
        info!("probe runtime stopped");
    }
}

fn new_id() -> String {
    random_hex(12).unwrap_or_else(|_| format!("{:x}", probe_core::unix_now_ms()))
}

fn recompute_deadline(last: Option<Instant>, interval_secs: u64, now: Instant) -> Instant {
    match last {
        Some(prev) => (prev + Duration::from_secs(interval_secs)).max(now),
        None => now,
    }
}

async fn local_manual_only_loop(
    state: Arc<ProbeState>,
    mut local_rx: mpsc::Receiver<LocalTaskCommand>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let mut cpu_sampler = CpuSampler::new();
    let boot_id = read_boot_id();
    let static_info = collect_static_info();
    let mut sent_static = false;

    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => if *shutdown_rx.borrow() { break; },
            Some(cmd) = local_rx.recv() => {
                let si = if !sent_static {
                    sent_static = true;
                    Some(static_info.clone())
                } else {
                    None
                };
                handle_local_task(&state, cmd, &mut cpu_sampler, &boot_id, si, &shutdown_rx).await;
            }
        }
    }
}

async fn local_collector_loop(
    state: Arc<ProbeState>,
    mut local_rx: mpsc::Receiver<LocalTaskCommand>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let boot_id = read_boot_id();
    let static_info = collect_static_info();
    let mut cpu_sampler = CpuSampler::new();
    let mut sent_static = false;
    let mut cfg_rx = state.subscribe_config();

    let start = Instant::now();
    let mut last_metrics: Option<Instant> = None;
    let mut last_traffic: Option<Instant> = None;
    let mut last_heartbeat: Option<Instant> = None;
    let mut last_disk: Option<Instant> = None;
    let mut last_net: Option<Instant> = None;
    let mut last_ip: Option<Instant> = None;
    let mut last_svc: Option<Instant> = None;

    let mut next_metrics = start;
    let mut next_traffic = start;
    let mut next_heartbeat = start;
    let mut next_disk = start;
    let mut next_net = start + Duration::from_secs(45);
    let mut next_ip = start + Duration::from_secs(10);
    let mut next_svc = start + Duration::from_secs(90);

    loop {
        if *shutdown_rx.borrow() {
            break;
        }
        let Some(probe_db) = state.db_opt() else {
            break;
        };
        let cfg = probe_db
            .call("load local probe config", |conn| load_agent_config(conn))
            .await
            .unwrap_or_default();
        let now = Instant::now();

        let metrics_due = now >= next_metrics;
        let traffic_due =
            now >= next_traffic || (metrics_due && next_traffic <= now + Duration::from_secs(1));
        let disk_due = now >= next_disk
            || !sent_static
            || (metrics_due && next_disk <= now + Duration::from_secs(1));
        let mut reported = false;

        if metrics_due {
            let metrics = collect_resource_metrics(
                &mut cpu_sampler,
                cfg.nic_filter.as_deref(),
                disk_due,
                traffic_due,
            )
            .await;
            let item = ReportItem {
                report_id: new_id(),
                ts: unix_now_secs(),
                boot_id: boot_id.clone(),
                static_info: if !sent_static {
                    sent_static = true;
                    Some(static_info.clone())
                } else {
                    None
                },
                metrics: Some(metrics),
                traffic_sample: None,
                disk_sample: None,
                net_quality_round: None,
                public_ips: None,
                service_checks: None,
                speedtest_result: None,
                task_update: None,
            };
            ingest_local_item(&state, item).await;
            reported = true;
            let after = Instant::now();
            last_metrics = Some(after);
            next_metrics = after + Duration::from_secs(cfg.intervals.resource_interval_secs.max(1));
            if traffic_due {
                last_traffic = Some(after);
                next_traffic =
                    after + Duration::from_secs(cfg.intervals.traffic_interval_secs.max(1));
            }
            if disk_due {
                last_disk = Some(after);
                next_disk = after + Duration::from_secs(cfg.intervals.disk_interval_secs.max(1));
            }
        } else if traffic_due || disk_due {
            let tsamp = if traffic_due {
                Some(collect_traffic_sample(cfg.nic_filter.as_deref()))
            } else {
                None
            };
            let dsamp = if disk_due {
                Some(collect_disk_sample())
            } else {
                None
            };
            ingest_local_item(
                &state,
                ReportItem {
                    report_id: new_id(),
                    ts: unix_now_secs(),
                    boot_id: boot_id.clone(),
                    static_info: None,
                    metrics: None,
                    traffic_sample: tsamp,
                    disk_sample: dsamp,
                    net_quality_round: None,
                    public_ips: None,
                    service_checks: None,
                    speedtest_result: None,
                    task_update: None,
                },
            )
            .await;
            reported = true;
            let after = Instant::now();
            if traffic_due {
                last_traffic = Some(after);
                next_traffic =
                    after + Duration::from_secs(cfg.intervals.traffic_interval_secs.max(1));
            }
            if disk_due {
                last_disk = Some(after);
                next_disk = after + Duration::from_secs(cfg.intervals.disk_interval_secs.max(1));
            }
        }

        if reported {
            let after = Instant::now();
            last_heartbeat = Some(after);
            next_heartbeat = after + Duration::from_secs(cfg.intervals.heartbeat_interval_secs);
        } else if now >= next_heartbeat {
            let ts = unix_now_secs();
            let _ = probe_db
                .call("update local heartbeat", move |conn| {
                    conn.execute(
                        "UPDATE servers SET last_seen_at=?1, updated_at=?1 WHERE id='local-hub'",
                        [ts],
                    )
                })
                .await;
            let after = Instant::now();
            last_heartbeat = Some(after);
            next_heartbeat = after + Duration::from_secs(cfg.intervals.heartbeat_interval_secs);
        }

        if now >= next_net {
            let st = Arc::clone(&state);
            let targets = cfg.enabled_net_targets.clone();
            let packets = cfg.intervals.net_quality_packets;
            let cancel = shutdown_rx.clone();
            let b = boot_id.clone();
            tokio::spawn(async move {
                let round = run_net_quality_round(&targets, packets, cancel).await;
                ingest_local_item(
                    &st,
                    ReportItem {
                        report_id: new_id(),
                        ts: round.ts,
                        boot_id: b,
                        static_info: None,
                        metrics: None,
                        traffic_sample: None,
                        disk_sample: None,
                        net_quality_round: Some(round),
                        public_ips: None,
                        service_checks: None,
                        speedtest_result: None,
                        task_update: None,
                    },
                )
                .await;
            });
            last_net = Some(now);
            next_net = now + Duration::from_secs(cfg.intervals.net_quality_interval_secs);
        }

        if now >= next_ip {
            let st = Arc::clone(&state);
            let b = boot_id.clone();
            tokio::spawn(async move {
                let obs = detect_public_ips().await;
                ingest_local_item(
                    &st,
                    ReportItem {
                        report_id: new_id(),
                        ts: unix_now_secs(),
                        boot_id: b,
                        static_info: None,
                        metrics: None,
                        traffic_sample: None,
                        disk_sample: None,
                        net_quality_round: None,
                        public_ips: Some(obs),
                        service_checks: None,
                        speedtest_result: None,
                        task_update: None,
                    },
                )
                .await;
            });
            last_ip = Some(now);
            next_ip = now + Duration::from_secs(cfg.intervals.public_ip_interval_secs);
        }

        if now >= next_svc {
            let st = Arc::clone(&state);
            let svcs = cfg.enabled_services.clone();
            let cancel = shutdown_rx.clone();
            let b = boot_id.clone();
            tokio::spawn(async move {
                let checks = run_service_checks(&svcs, None, None, cancel).await;
                ingest_local_item(
                    &st,
                    ReportItem {
                        report_id: new_id(),
                        ts: unix_now_secs(),
                        boot_id: b,
                        static_info: None,
                        metrics: None,
                        traffic_sample: None,
                        disk_sample: None,
                        net_quality_round: None,
                        public_ips: None,
                        service_checks: Some(checks),
                        speedtest_result: None,
                        task_update: None,
                    },
                )
                .await;
            });
            last_svc = Some(now);
            next_svc = now + Duration::from_secs(cfg.intervals.services_interval_secs);
        }

        let wake = next_metrics
            .min(next_traffic)
            .min(next_disk)
            .min(next_heartbeat)
            .min(next_net)
            .min(next_ip)
            .min(next_svc);
        let sleep_dur = wake
            .saturating_duration_since(Instant::now())
            .min(Duration::from_secs(60))
            .max(Duration::from_millis(200));

        tokio::select! {
            _ = shutdown_rx.changed() => if *shutdown_rx.borrow() { break; },
            Ok(()) = cfg_rx.changed() => {
                // Reload config immediately and pull deadlines forward if intervals were shortened.
                if let Ok(new_cfg) = probe_db.call("reload local probe config", |conn| load_agent_config(conn)).await {
                    let now = Instant::now();
                    next_metrics = recompute_deadline(last_metrics, new_cfg.intervals.resource_interval_secs, now);
                    next_traffic = recompute_deadline(last_traffic, new_cfg.intervals.traffic_interval_secs, now);
                    next_heartbeat = recompute_deadline(last_heartbeat, new_cfg.intervals.heartbeat_interval_secs, now);
                    if last_disk.is_some() {
                        next_disk = recompute_deadline(last_disk, new_cfg.intervals.disk_interval_secs, now);
                    }
                    if last_net.is_some() {
                        next_net = recompute_deadline(last_net, new_cfg.intervals.net_quality_interval_secs, now);
                    }
                    if last_ip.is_some() {
                        next_ip = recompute_deadline(last_ip, new_cfg.intervals.public_ip_interval_secs, now);
                    }
                    if last_svc.is_some() {
                        next_svc = recompute_deadline(last_svc, new_cfg.intervals.services_interval_secs, now);
                    }
                }
            }
            Some(cmd) = local_rx.recv() => {
                handle_local_task(&state, cmd, &mut cpu_sampler, &boot_id, None, &shutdown_rx).await;
            }
            _ = tokio::time::sleep(sleep_dur) => {}
        }
    }
}

async fn mark_local_task_state(
    state: &Arc<ProbeState>,
    task_id: &str,
    new_state: &str,
    msg: Option<&str>,
) {
    let Some(probe_db) = state.db_opt() else {
        return;
    };
    let tid = task_id.to_owned();
    let st = new_state.to_owned();
    let m = msg.map(str::to_owned);
    let now = unix_now_secs();
    let _ = probe_db
        .call("update local task state", move |conn| {
            conn.execute(
                "UPDATE probe_tasks SET state=?2, message=?3, updated_at=?4
                 WHERE task_id=?1 AND server_id='local-hub' AND state IN ('pending','dispatched','running')",
                params![tid, st, m, now],
            )
        })
        .await;
}

async fn local_task_is_cancelled(state: &Arc<ProbeState>, task_id: &str) -> bool {
    let Some(probe_db) = state.db_opt() else {
        return true;
    };
    let tid = task_id.to_owned();
    probe_db
        .call("check local task cancelled", move |conn| {
            conn.query_row(
                "SELECT state='cancelled' FROM probe_tasks WHERE task_id=?1 AND server_id='local-hub'",
                [tid],
                |r| r.get(0),
            )
            .optional()
        })
        .await
        .ok()
        .flatten()
        .unwrap_or(false)
}

async fn handle_local_task(
    state: &Arc<ProbeState>,
    cmd: LocalTaskCommand,
    cpu_sampler: &mut CpuSampler,
    boot_id: &str,
    static_info: Option<probe_core::StaticInfo>,
    shutdown_rx: &watch::Receiver<bool>,
) {
    let Some(probe_db) = state.db_opt() else {
        return;
    };
    let tid = cmd.task_id;
    if local_task_is_cancelled(state, &tid).await {
        return;
    }
    let cfg = probe_db
        .call("load config for local task", |conn| load_agent_config(conn))
        .await
        .unwrap_or_default();

    match cmd.task {
        TaskType::CollectMetrics => {
            mark_local_task_state(state, &tid, "running", None).await;
            let m =
                collect_resource_metrics(cpu_sampler, cfg.nic_filter.as_deref(), true, true).await;
            ingest_local_item(
                state,
                ReportItem {
                    report_id: new_id(),
                    ts: unix_now_secs(),
                    boot_id: boot_id.to_owned(),
                    static_info,
                    metrics: Some(m),
                    traffic_sample: None,
                    disk_sample: None,
                    net_quality_round: None,
                    public_ips: None,
                    service_checks: None,
                    speedtest_result: None,
                    task_update: Some(TaskUpdate {
                        task_id: tid,
                        state: TaskState::Completed,
                        message: None,
                    }),
                },
            )
            .await;
        }
        TaskType::NetQuality => {
            mark_local_task_state(state, &tid, "running", None).await;
            let st = Arc::clone(state);
            let cancel = shutdown_rx.clone();
            let b = boot_id.to_owned();
            tokio::spawn(async move {
                let round = run_net_quality_round(
                    &cfg.enabled_net_targets,
                    cfg.intervals.net_quality_packets,
                    cancel,
                )
                .await;
                ingest_local_item(
                    &st,
                    ReportItem {
                        report_id: new_id(),
                        ts: round.ts,
                        boot_id: b,
                        static_info: None,
                        metrics: None,
                        traffic_sample: None,
                        disk_sample: None,
                        net_quality_round: Some(round),
                        public_ips: None,
                        service_checks: None,
                        speedtest_result: None,
                        task_update: Some(TaskUpdate {
                            task_id: tid,
                            state: TaskState::Completed,
                            message: None,
                        }),
                    },
                )
                .await;
            });
        }
        TaskType::PublicIp => {
            mark_local_task_state(state, &tid, "running", None).await;
            let st = Arc::clone(state);
            let b = boot_id.to_owned();
            tokio::spawn(async move {
                let obs = detect_public_ips().await;
                ingest_local_item(
                    &st,
                    ReportItem {
                        report_id: new_id(),
                        ts: unix_now_secs(),
                        boot_id: b,
                        static_info: None,
                        metrics: None,
                        traffic_sample: None,
                        disk_sample: None,
                        net_quality_round: None,
                        public_ips: Some(obs),
                        service_checks: None,
                        speedtest_result: None,
                        task_update: Some(TaskUpdate {
                            task_id: tid,
                            state: TaskState::Completed,
                            message: None,
                        }),
                    },
                )
                .await;
            });
        }
        TaskType::ServiceCheck {
            service_id,
            ip_version,
        } => {
            mark_local_task_state(state, &tid, "running", None).await;
            let st = Arc::clone(state);
            let cancel = shutdown_rx.clone();
            let b = boot_id.to_owned();
            tokio::spawn(async move {
                let checks = run_service_checks(
                    &cfg.enabled_services,
                    service_id.as_deref(),
                    ip_version,
                    cancel,
                )
                .await;
                ingest_local_item(
                    &st,
                    ReportItem {
                        report_id: new_id(),
                        ts: unix_now_secs(),
                        boot_id: b,
                        static_info: None,
                        metrics: None,
                        traffic_sample: None,
                        disk_sample: None,
                        net_quality_round: None,
                        public_ips: None,
                        service_checks: Some(checks),
                        speedtest_result: None,
                        task_update: Some(TaskUpdate {
                            task_id: tid,
                            state: TaskState::Completed,
                            message: None,
                        }),
                    },
                )
                .await;
            });
        }
        TaskType::Speedtest { preset } => {
            let (cancel_tx, cancel_rx) = watch::channel(false);
            let acquired = {
                if let Ok(mut g) = state.local_speedtest_cancel.lock() {
                    if g.is_some() {
                        false
                    } else {
                        *g = Some((tid.clone(), cancel_tx.clone()));
                        true
                    }
                } else {
                    false
                }
            };
            if !acquired {
                mark_local_task_state(state, &tid, "failed", Some("已有测速任务正在执行")).await;
                return;
            }
            mark_local_task_state(state, &tid, "running", None).await;
            let st = Arc::clone(state);
            let b = boot_id.to_owned();
            let mut shut = shutdown_rx.clone();
            tokio::spawn(async move {
                let fut = run_manual_speedtest(tid.clone(), preset, cancel_rx);
                tokio::pin!(fut);
                let result = tokio::select! {
                    r = &mut fut => r,
                    _ = shut.changed() => {
                        let _ = cancel_tx.send(true);
                        fut.await
                    }
                };
                if let Ok(mut g) = st.local_speedtest_cancel.lock()
                    && g.as_ref().is_some_and(|(id, _)| id == &tid)
                {
                    *g = None;
                }
                let tstate = match result.status.as_str() {
                    "cancelled" => TaskState::Cancelled,
                    "failed" => TaskState::Failed,
                    _ => TaskState::Completed,
                };
                let msg = result.error.clone();
                ingest_local_item(
                    &st,
                    ReportItem {
                        report_id: new_id(),
                        ts: unix_now_secs(),
                        boot_id: b,
                        static_info: None,
                        metrics: None,
                        traffic_sample: None,
                        disk_sample: None,
                        net_quality_round: None,
                        public_ips: None,
                        service_checks: None,
                        speedtest_result: Some(result),
                        task_update: Some(TaskUpdate {
                            task_id: tid,
                            state: tstate,
                            message: msg,
                        }),
                    },
                )
                .await;
            });
        }
    }
}

async fn ingest_local_item(state: &Arc<ProbeState>, item: ReportItem) {
    let Some(probe_db) = state.db_opt() else {
        return;
    };
    let tz = state.hub_time_zone().await;
    let items = [item];
    let res = probe_db
        .call("ingest local probe sample", move |conn| {
            ingest_report_items(conn, "local-hub", AGENT_VERSION, &items, tz, None)
        })
        .await;
    match res {
        Ok(outcome) => {
            for (ipv, ip) in outcome.changed_ips {
                state.spawn_ip_refresh("local-hub".to_owned(), ipv, ip, IpRefreshScope::All);
            }
        }
        Err(err) => warn!(error = %err, "local probe sample ingest failed"),
    }
}

async fn maintenance_loop(state: Arc<ProbeState>, mut shutdown_rx: watch::Receiver<bool>) {
    let mut next_rollup = Instant::now() + Duration::from_secs(120);
    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => if *shutdown_rx.borrow() { break; },
            _ = tokio::time::sleep(Duration::from_secs(30)) => {}
        }
        let Some(probe_db) = state.db_opt() else {
            break;
        };
        let now_secs = unix_now_secs();
        state.purge_expired_pending(now_secs);
        let _ = probe_db
            .call("expire stale probe tasks", move |conn| {
                expire_stale_tasks(conn, now_secs)
            })
            .await;

        if Instant::now() >= next_rollup {
            match probe_db
                .call("rollup and prune probe history", move |conn| {
                    rollup_and_prune(conn, now_secs)
                })
                .await
            {
                Ok((_, pruned)) => info!(pruned, "probe history rollup and prune complete"),
                Err(err) => warn!(error = %err, "probe rollup failed"),
            }
            next_rollup = Instant::now() + Duration::from_secs(6 * 3600);
        }
    }
}

async fn ip_scheduler_loop(state: Arc<ProbeState>, mut shutdown_rx: watch::Receiver<bool>) {
    let mut cfg_rx = state.subscribe_config();
    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => if *shutdown_rx.borrow() { break; },
            Ok(()) = cfg_rx.changed() => {}
            _ = tokio::time::sleep(Duration::from_secs(300)) => {}
        }
        let Some(probe_db) = state.db_opt() else {
            break;
        };
        let now = unix_now_secs();
        let candidates = probe_db
            .call("find stale ip quality entries", move |conn| {
                let cfg = load_agent_config(conn)?;
                let risk_cutoff = now - cfg.intervals.ip_risk_interval_secs as i64;
                let meta_cutoff = now - cfg.intervals.ip_meta_interval_secs as i64;
                let mut stmt = conn.prepare("SELECT id, CASE WHEN ipv4_error IS NULL THEN ipv4 END, CASE WHEN ipv6_error IS NULL THEN ipv6 END FROM servers WHERE revoked=0")?;
                let rows = stmt
                    .query_map([], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, Option<String>>(1)?,
                            r.get::<_, Option<String>>(2)?,
                        ))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                let mut due = Vec::new();
                for (sid, v4, v6) in rows {
                    for (ipv, ip_opt) in [(4u8, v4), (6u8, v6)] {
                        let Some(ip) = ip_opt else { continue };
                        let last_risk: Option<i64> = conn
                            .query_row(
                                "SELECT MAX(checked_at) FROM ip_quality_snapshots WHERE server_id=?1 AND ip_version=?2 AND ip=?3 AND kind='risk' AND is_current=1",
                                params![&sid, ipv as i64, &ip],
                                |r| r.get(0),
                            )
                            .optional()?
                            .flatten();
                        let last_meta: Option<i64> = conn
                            .query_row(
                                "SELECT MAX(checked_at) FROM ip_quality_snapshots WHERE server_id=?1 AND ip_version=?2 AND ip=?3 AND kind='meta' AND is_current=1",
                                params![&sid, ipv as i64, &ip],
                                |r| r.get(0),
                            )
                            .optional()?
                            .flatten();
                        let need_risk = last_risk.is_none_or(|ts| ts < risk_cutoff);
                        let need_meta = last_meta.is_none_or(|ts| ts < meta_cutoff);
                        let scope = match (need_risk, need_meta) {
                            (true, true) => Some(IpRefreshScope::All),
                            (true, false) => Some(IpRefreshScope::RiskOnly),
                            (false, true) => Some(IpRefreshScope::MetaOnly),
                            (false, false) => None,
                        };
                        if let Some(sc) = scope {
                            due.push((sid.clone(), ipv, ip, sc));
                        }
                    }
                }
                Ok(due)
            })
            .await
            .unwrap_or_default();

        // Stagger: refresh at most 1 IP per tick so free API tiers aren't burst-hit.
        if let Some((sid, ipv, ip, scope)) = candidates.into_iter().next() {
            state.spawn_ip_refresh(sid, ipv, ip, scope);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recompute_deadline_pulls_forward_when_interval_shortened() {
        let t0 = Instant::now();
        let now = t0 + Duration::from_secs(40);
        // Previously 120s interval would wake at t0+120; shortening to 30s pulls deadline to now.
        assert_eq!(recompute_deadline(Some(t0), 30, now), now);
        // Shortening to 60s pulls deadline to t0+60 (not t0+120).
        assert_eq!(
            recompute_deadline(Some(t0), 60, now),
            t0 + Duration::from_secs(60)
        );
    }

    #[test]
    fn disk_deadline_triggers_independently_when_shorter_than_resource_interval() {
        let t0 = Instant::now();
        let next_metrics = recompute_deadline(Some(t0), 300, t0);
        let next_disk = recompute_deadline(Some(t0), 60, t0);
        assert_eq!(next_disk, t0 + Duration::from_secs(60));
        assert_eq!(next_metrics, t0 + Duration::from_secs(300));
        assert!(next_disk < next_metrics);
        let at_60 = t0 + Duration::from_secs(60);
        assert!(at_60 >= next_disk);
        assert!(at_60 < next_metrics);
        // Shortening disk interval from 300s to 60s pulls deadline forward immediately.
        let at_45 = t0 + Duration::from_secs(45);
        assert_eq!(recompute_deadline(Some(t0), 60, at_45), at_60);
    }
}
