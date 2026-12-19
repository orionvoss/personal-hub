//! Probe background runtime: local VPS self-collection, staggered IP quality checks,
//! periodic rollups/retention, and zero-DB-hit pending task cache for agent polling.

use super::{
    ingest::ingest_report_items,
    ip_quality::refresh_server_ip_quality,
    secrets::ProbeSecrets,
    storage::{ProbeDb, ensure_local_server, load_agent_config, rollup_and_prune},
};
use crate::core::{dates, storage::Database};
use chrono_tz::Tz;
use probe_core::{
    AGENT_VERSION, PendingTask, ReportItem, TaskState, TaskType, TaskUpdate,
    net_quality::run_net_quality_round,
    public_ip::detect_public_ips,
    random_hex,
    services::run_service_checks,
    speedtest::run_manual_speedtest,
    sysinfo::{CpuSampler, collect_resource_metrics, collect_static_info, read_boot_id},
    unix_now_secs,
};
use rusqlite::{OptionalExtension, params};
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
    pub(crate) probe_db: Arc<ProbeDb>,
    pub(crate) main_db: Arc<Database>,
    pub(crate) secrets: Arc<ProbeSecrets>,
    task_cache: Mutex<TaskCache>,
    local_tx: Mutex<Option<mpsc::Sender<LocalTaskCommand>>>,
    local_speedtest_cancel: Mutex<Option<(String, watch::Sender<bool>)>>,
    ip_inflight: Arc<Mutex<HashSet<(String, u8)>>>,
}

impl ProbeState {
    pub(crate) fn new(
        probe_db: Arc<ProbeDb>,
        main_db: Arc<Database>,
        secrets: Arc<ProbeSecrets>,
    ) -> Self {
        Self {
            probe_db,
            main_db,
            secrets,
            task_cache: Mutex::new(TaskCache::default()),
            local_tx: Mutex::new(None),
            local_speedtest_cancel: Mutex::new(None),
            ip_inflight: Arc::new(Mutex::new(HashSet::new())),
        }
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
    ) -> (Vec<PendingTask>, Vec<String>) {
        let Ok(mut cache) = self.task_cache.lock() else {
            return (Vec::new(), Vec::new());
        };
        let pending = cache
            .pending_by_server
            .remove(server_id)
            .unwrap_or_default();
        let cancelled = cache
            .cancelled_by_server
            .remove(server_id)
            .map(|s| s.into_iter().collect())
            .unwrap_or_default();
        (pending, cancelled)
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

    /// Spawn an async IP quality refresh for `(server_id, ip_version, ip)` with single-flight protection.
    pub(crate) fn spawn_ip_refresh(
        self: &Arc<Self>,
        server_id: String,
        ip_version: u8,
        ip: String,
    ) -> bool {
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
                &state.probe_db,
                &state.secrets,
                &server_id,
                ip_version,
                &ip,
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

pub(crate) struct ProbeRuntime {
    shutdown_tx: watch::Sender<bool>,
    handles: Vec<tokio::task::JoinHandle<()>>,
}

impl ProbeRuntime {
    pub(crate) async fn start(state: Arc<ProbeState>) -> Result<Self, String> {
        let (cfg_ver, pending_rows) = state
            .probe_db
            .call("initialize probe runtime state", |conn| {
                ensure_local_server(conn)?;
                let cfg = load_agent_config(conn)?;
                let mut stmt = conn.prepare(
                    "SELECT task_id, server_id, task_json, created_at FROM probe_tasks WHERE state='pending' ORDER BY created_at ASC",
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

        let auto_disabled =
            std::env::var_os("PERSONAL_HUB_PROBE_DISABLE_AUTO").is_some_and(|v| v == "1");
        if !auto_disabled {
            let st_local = Arc::clone(&state);
            let rx_local = shutdown_rx.clone();
            handles.push(tokio::spawn(local_collector_loop(
                st_local, local_rx, rx_local,
            )));

            let st_maint = Arc::clone(&state);
            let rx_maint = shutdown_rx.clone();
            handles.push(tokio::spawn(maintenance_loop(st_maint, rx_maint)));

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

    let now = Instant::now();
    let mut next_metrics = now;
    let mut next_disk = now;
    let mut next_net = now + Duration::from_secs(45);
    let mut next_ip = now + Duration::from_secs(10);
    let mut next_svc = now + Duration::from_secs(90);

    loop {
        if *shutdown_rx.borrow() {
            break;
        }
        let cfg = state
            .probe_db
            .call("load local probe config", |conn| load_agent_config(conn))
            .await
            .unwrap_or_default();
        let now = Instant::now();

        if now >= next_metrics {
            let include_disk = now >= next_disk || !sent_static;
            let metrics =
                collect_resource_metrics(&mut cpu_sampler, cfg.nic_filter.as_deref(), include_disk)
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
                net_quality_round: None,
                public_ips: None,
                service_checks: None,
                speedtest_result: None,
                task_update: None,
            };
            ingest_local_item(&state, item).await;
            next_metrics =
                Instant::now() + Duration::from_secs(cfg.intervals.resource_interval_secs);
            if include_disk {
                next_disk = Instant::now() + Duration::from_secs(cfg.intervals.disk_interval_secs);
            }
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
                        net_quality_round: Some(round),
                        public_ips: None,
                        service_checks: None,
                        speedtest_result: None,
                        task_update: None,
                    },
                )
                .await;
            });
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
                        net_quality_round: None,
                        public_ips: Some(obs),
                        service_checks: None,
                        speedtest_result: None,
                        task_update: None,
                    },
                )
                .await;
            });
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
                        net_quality_round: None,
                        public_ips: None,
                        service_checks: Some(checks),
                        speedtest_result: None,
                        task_update: None,
                    },
                )
                .await;
            });
            next_svc = now + Duration::from_secs(cfg.intervals.services_interval_secs);
        }

        let wake = next_metrics.min(next_net).min(next_ip).min(next_svc);
        let sleep_dur = wake
            .saturating_duration_since(Instant::now())
            .min(Duration::from_secs(15))
            .max(Duration::from_millis(200));

        tokio::select! {
            _ = shutdown_rx.changed() => if *shutdown_rx.borrow() { break; },
            Some(cmd) = local_rx.recv() => {
                handle_local_task(&state, cmd, &mut cpu_sampler, &boot_id, None, &shutdown_rx).await;
            }
            _ = tokio::time::sleep(sleep_dur) => {}
        }
    }
}

async fn handle_local_task(
    state: &Arc<ProbeState>,
    cmd: LocalTaskCommand,
    cpu_sampler: &mut CpuSampler,
    boot_id: &str,
    static_info: Option<probe_core::StaticInfo>,
    shutdown_rx: &watch::Receiver<bool>,
) {
    let cfg = state
        .probe_db
        .call("load config for local task", |conn| load_agent_config(conn))
        .await
        .unwrap_or_default();
    let tid = cmd.task_id;
    match cmd.task {
        TaskType::CollectMetrics => {
            let m = collect_resource_metrics(cpu_sampler, cfg.nic_filter.as_deref(), true).await;
            ingest_local_item(
                state,
                ReportItem {
                    report_id: new_id(),
                    ts: unix_now_secs(),
                    boot_id: boot_id.to_owned(),
                    static_info,
                    metrics: Some(m),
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
            if let Ok(mut g) = state.local_speedtest_cancel.lock() {
                *g = Some((tid.clone(), cancel_tx.clone()));
            }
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
    let tz = state.hub_time_zone().await;
    let items = [item];
    let res = state
        .probe_db
        .call("ingest local probe sample", move |conn| {
            ingest_report_items(conn, "local-hub", AGENT_VERSION, &items, tz, None)
        })
        .await;
    match res {
        Ok(outcome) => {
            for (ipv, ip) in outcome.changed_ips {
                state.spawn_ip_refresh("local-hub".to_owned(), ipv, ip);
            }
        }
        Err(err) => warn!(error = %err, "local probe sample ingest failed"),
    }
}

async fn maintenance_loop(state: Arc<ProbeState>, mut shutdown_rx: watch::Receiver<bool>) {
    // Run rollups periodically (every 6 hours) without causing write spikes.
    let mut first = true;
    loop {
        let wait = if first {
            first = false;
            Duration::from_secs(120)
        } else {
            Duration::from_secs(6 * 3600)
        };
        tokio::select! {
            _ = shutdown_rx.changed() => if *shutdown_rx.borrow() { break; },
            _ = tokio::time::sleep(wait) => {}
        }
        let now = unix_now_secs();
        match state
            .probe_db
            .call("rollup and prune probe history", move |conn| {
                rollup_and_prune(conn, now)
            })
            .await
        {
            Ok((_, pruned)) => info!(pruned, "probe history rollup and prune complete"),
            Err(err) => warn!(error = %err, "probe rollup failed"),
        }
    }
}

async fn ip_scheduler_loop(state: Arc<ProbeState>, mut shutdown_rx: watch::Receiver<bool>) {
    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => if *shutdown_rx.borrow() { break; },
            _ = tokio::time::sleep(Duration::from_secs(300)) => {}
        }
        let now = unix_now_secs();
        let candidates = state
            .probe_db
            .call("find stale ip quality entries", move |conn| {
                let cfg = load_agent_config(conn)?;
                let cutoff = now - cfg.intervals.ip_risk_interval_secs as i64;
                let mut stmt = conn.prepare("SELECT id, ipv4, ipv6 FROM servers WHERE revoked=0")?;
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
                        let last: Option<i64> = conn
                            .query_row(
                                "SELECT MAX(checked_at) FROM ip_quality_snapshots WHERE server_id=?1 AND ip_version=?2 AND ip=?3 AND is_current=1",
                                params![&sid, ipv as i64, &ip],
                                |r| r.get(0),
                            )
                            .optional()?
                            .flatten();
                        if last.is_none_or(|ts| ts < cutoff) {
                            due.push((sid.clone(), ipv, ip));
                        }
                    }
                }
                Ok(due)
            })
            .await
            .unwrap_or_default();

        // Stagger: refresh at most 1 IP per 5-minute tick so free API tiers aren't burst-hit.
        if let Some((sid, ipv, ip)) = candidates.into_iter().next() {
            state.spawn_ip_refresh(sid, ipv, ip);
        }
    }
}
