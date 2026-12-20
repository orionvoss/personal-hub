//! Probe background runtime: local VPS self-collection, staggered IP quality checks,
//! periodic rollups/retention, cached config/health, and event-driven task/IP notifications.

use super::{
    ingest::ingest_report_items,
    ip_quality::{IpRefreshScope, refresh_server_ip_quality},
    secrets::ProbeSecrets,
    storage::{ProbeDb, ensure_local_server, load_agent_config, rollup_and_prune},
};
use crate::core::{dates, http::ApiError, storage::Database};
use chrono_tz::Tz;
use probe_core::{
    AGENT_VERSION, AgentConfig, PendingTask, ReportItem, StaticInfo, TaskState, TaskType,
    TaskUpdate, loopback_test_enabled,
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
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::{Notify, broadcast, watch};
use tracing::{info, warn};

const CANCEL_CACHE_TTL_SECS: i64 = 120;

#[derive(Default)]
struct TaskCache {
    config: AgentConfig,
    pending_by_server: HashMap<String, Vec<PendingTask>>,
    cancelled_by_server: HashMap<String, Vec<(String, i64)>>,
    next_waiter_gen: u64,
    agent_waiters: HashMap<String, (u64, Arc<Notify>)>,
}

pub(crate) struct ProbeState {
    probe_db: Mutex<Result<Arc<ProbeDb>, &'static str>>,
    pub(crate) main_db: Arc<Database>,
    pub(crate) secrets: Result<Arc<ProbeSecrets>, &'static str>,
    undecryptable_keys: AtomicUsize,
    task_cache: Mutex<TaskCache>,
    config_watch: watch::Sender<i64>,
    shutdown_tx: watch::Sender<bool>,
    task_events: broadcast::Sender<String>,
    ip_events: broadcast::Sender<String>,
    local_cpu_sampler: tokio::sync::Mutex<CpuSampler>,
    local_boot_id: String,
    local_static_info: StaticInfo,
    local_static_sent: AtomicBool,
    local_task_cancels: Mutex<HashMap<String, (bool, watch::Sender<bool>)>>,
    ip_inflight: Arc<Mutex<HashSet<(String, u8)>>>,
}

impl ProbeState {
    pub(crate) fn new(
        probe_db: Arc<ProbeDb>,
        main_db: Arc<Database>,
        secrets: Result<Arc<ProbeSecrets>, &'static str>,
    ) -> Self {
        let (config_watch, _) = watch::channel(1i64);
        let (shutdown_tx, _) = watch::channel(false);
        let (task_events, _) = broadcast::channel(64);
        let (ip_events, _) = broadcast::channel(64);
        let auto_disabled =
            std::env::var_os("PERSONAL_HUB_PROBE_DISABLE_AUTO").is_some_and(|v| v == "1");
        let (local_boot_id, local_static_info) = if auto_disabled {
            (String::new(), empty_static_info())
        } else {
            (read_boot_id(), collect_static_info())
        };
        Self {
            probe_db: Mutex::new(Ok(probe_db)),
            main_db,
            secrets,
            undecryptable_keys: AtomicUsize::new(0),
            task_cache: Mutex::new(TaskCache::default()),
            config_watch,
            shutdown_tx,
            task_events,
            ip_events,
            local_cpu_sampler: tokio::sync::Mutex::new(CpuSampler::new()),
            local_boot_id,
            local_static_info,
            local_static_sent: AtomicBool::new(false),
            local_task_cancels: Mutex::new(HashMap::new()),
            ip_inflight: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    pub(crate) fn degraded(main_db: Arc<Database>, db_error: &'static str) -> Self {
        let (config_watch, _) = watch::channel(1i64);
        let (shutdown_tx, _) = watch::channel(false);
        let (task_events, _) = broadcast::channel(64);
        let (ip_events, _) = broadcast::channel(64);
        Self {
            probe_db: Mutex::new(Err(db_error)),
            main_db,
            secrets: Err("probe_db_unavailable"),
            undecryptable_keys: AtomicUsize::new(0),
            task_cache: Mutex::new(TaskCache::default()),
            config_watch,
            shutdown_tx,
            task_events,
            ip_events,
            local_cpu_sampler: tokio::sync::Mutex::new(CpuSampler::new()),
            local_boot_id: String::new(),
            local_static_info: empty_static_info(),
            local_static_sent: AtomicBool::new(false),
            local_task_cancels: Mutex::new(HashMap::new()),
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

    pub(crate) fn health_json(&self) -> Value {
        let undecryptable = self.undecryptable_keys.load(Ordering::Relaxed);
        json!({
            "db_ok": self.db_opt().is_some(),
            "key_ok": self.secrets_opt().is_some() && undecryptable == 0,
            "key_error": self.key_error(),
            "undecryptable_keys": undecryptable,
        })
    }

    pub(crate) async fn refresh_key_health(&self) {
        let Some(secrets) = self.secrets_opt() else {
            self.undecryptable_keys.store(0, Ordering::Relaxed);
            return;
        };
        let Some(probe_db) = self.db_opt() else {
            return;
        };
        let rows: Vec<(String, String)> = probe_db
            .call("load probe api key envelopes for health", |conn| {
                let mut stmt =
                    conn.prepare("SELECT provider, encrypted_value FROM probe_api_keys")?;
                let out = stmt
                    .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(out)
            })
            .await
            .unwrap_or_default();
        let mut undecryptable = 0usize;
        for (prov, enc) in rows {
            if secrets.open(&prov, &enc).is_err() {
                undecryptable += 1;
            }
        }
        self.undecryptable_keys
            .store(undecryptable, Ordering::Relaxed);
    }

    pub(crate) fn begin_shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
        self.wake_all_agents();
    }

    pub(crate) fn is_shutting_down(&self) -> bool {
        *self.shutdown_tx.borrow()
    }

    pub(crate) fn subscribe_shutdown(&self) -> watch::Receiver<bool> {
        self.shutdown_tx.subscribe()
    }

    pub(crate) fn subscribe_config(&self) -> watch::Receiver<i64> {
        self.config_watch.subscribe()
    }

    pub(crate) fn subscribe_task_events(&self) -> broadcast::Receiver<String> {
        self.task_events.subscribe()
    }

    pub(crate) fn notify_task(&self, task_id: &str) {
        let _ = self.task_events.send(task_id.to_owned());
    }

    pub(crate) fn subscribe_ip_events(&self) -> broadcast::Receiver<String> {
        self.ip_events.subscribe()
    }

    pub(crate) fn notify_ip(&self, server_id: &str) {
        let _ = self.ip_events.send(server_id.to_owned());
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

    pub(crate) fn cached_config(&self) -> AgentConfig {
        self.task_cache
            .lock()
            .map(|c| c.config.clone())
            .unwrap_or_default()
    }

    pub(crate) fn cached_config_version(&self) -> i64 {
        self.task_cache
            .lock()
            .map(|c| c.config.config_version)
            .unwrap_or(1)
    }

    pub(crate) fn set_cached_config(&self, cfg: AgentConfig) {
        let version = cfg.config_version;
        let waiters: Vec<Arc<Notify>> = if let Ok(mut cache) = self.task_cache.lock() {
            cache.config = cfg;
            cache
                .agent_waiters
                .values()
                .map(|(_, n)| Arc::clone(n))
                .collect()
        } else {
            Vec::new()
        };
        let _ = self.config_watch.send(version);
        for w in waiters {
            w.notify_one();
        }
    }

    fn wake_agent(&self, server_id: &str) {
        let waiter = self
            .task_cache
            .lock()
            .ok()
            .and_then(|c| c.agent_waiters.get(server_id).map(|(_, n)| Arc::clone(n)));
        if let Some(n) = waiter {
            n.notify_one();
        }
    }

    fn wake_all_agents(&self) {
        let waiters: Vec<Arc<Notify>> = self
            .task_cache
            .lock()
            .ok()
            .map(|c| {
                c.agent_waiters
                    .values()
                    .map(|(_, n)| Arc::clone(n))
                    .collect()
            })
            .unwrap_or_default();
        for w in waiters {
            w.notify_one();
        }
    }

    pub(crate) fn register_agent_waiter(&self, server_id: &str) -> (u64, Arc<Notify>) {
        let mut cache = self.task_cache.lock().expect("task cache lock");
        cache.next_waiter_gen = cache.next_waiter_gen.wrapping_add(1);
        let generation = cache.next_waiter_gen;
        let notify = Arc::new(Notify::new());
        if let Some((_, old)) = cache
            .agent_waiters
            .insert(server_id.to_owned(), (generation, Arc::clone(&notify)))
        {
            old.notify_one();
        }
        (generation, notify)
    }

    pub(crate) fn is_current_agent_waiter(&self, server_id: &str, generation: u64) -> bool {
        self.task_cache
            .lock()
            .ok()
            .and_then(|c| c.agent_waiters.get(server_id).map(|(g, _)| *g == generation))
            .unwrap_or(false)
    }

    pub(crate) fn enqueue_remote_task(&self, server_id: &str, pending: PendingTask) {
        let waiter = if let Ok(mut cache) = self.task_cache.lock() {
            cache
                .pending_by_server
                .entry(server_id.to_owned())
                .or_default()
                .push(pending);
            cache.agent_waiters.get(server_id).map(|(_, n)| Arc::clone(n))
        } else {
            None
        };
        if let Some(n) = waiter {
            n.notify_one();
        }
    }

    pub(crate) fn take_pending_and_cancelled_for_agent(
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
        let cancelled = if let Some(list) = cache.cancelled_by_server.get_mut(server_id) {
            list.retain(|(_, ts)| now.saturating_sub(*ts) <= CANCEL_CACHE_TTL_SECS);
            let out: Vec<String> = list.iter().map(|(id, _)| id.clone()).collect();
            if list.is_empty() {
                cache.cancelled_by_server.remove(server_id);
            }
            out
        } else {
            Vec::new()
        };
        (pending, cancelled)
    }

    pub(crate) fn has_pending_or_cancelled(&self, server_id: &str, now: i64) -> bool {
        let Ok(cache) = self.task_cache.lock() else {
            return false;
        };
        let has_pending = cache
            .pending_by_server
            .get(server_id)
            .is_some_and(|v| !v.is_empty());
        let has_cancelled = cache.cancelled_by_server.get(server_id).is_some_and(|v| {
            v.iter()
                .any(|(_, ts)| now.saturating_sub(*ts) <= CANCEL_CACHE_TTL_SECS)
        });
        has_pending || has_cancelled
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
            cache.cancelled_by_server.retain(|_, list| {
                list.retain(|(_, ts)| now.saturating_sub(*ts) <= CANCEL_CACHE_TTL_SECS);
                !list.is_empty()
            });
        }
    }

    pub(crate) fn clear_server_cache(&self, server_id: &str) {
        let waiter = if let Ok(mut cache) = self.task_cache.lock() {
            cache.pending_by_server.remove(server_id);
            cache.cancelled_by_server.remove(server_id);
            cache.agent_waiters.remove(server_id).map(|(_, n)| n)
        } else {
            None
        };
        if let Some(n) = waiter {
            n.notify_one();
        }
    }

    pub(crate) fn cancel_task(&self, server_id: &str, task_id: &str) {
        if server_id == "local-hub" {
            if let Ok(guard) = self.local_task_cancels.lock()
                && let Some((_, tx)) = guard.get(task_id)
            {
                let _ = tx.send(true);
            }
            self.notify_task(task_id);
            return;
        }
        let now = unix_now_secs();
        if let Ok(mut cache) = self.task_cache.lock() {
            if let Some(list) = cache.pending_by_server.get_mut(server_id) {
                list.retain(|t| t.task_id != task_id);
            }
            let entry = cache
                .cancelled_by_server
                .entry(server_id.to_owned())
                .or_default();
            entry.retain(|(id, ts)| id != task_id && now.saturating_sub(*ts) <= CANCEL_CACHE_TTL_SECS);
            entry.push((task_id.to_owned(), now));
        }
        self.wake_agent(server_id);
        self.notify_task(task_id);
    }

    pub(crate) fn local_boot_id(&self) -> String {
        if !self.local_boot_id.is_empty() {
            return self.local_boot_id.clone();
        }
        read_boot_id()
    }

    pub(crate) fn take_local_static_info(&self) -> Option<StaticInfo> {
        if self.local_static_sent.swap(true, Ordering::Relaxed) {
            return None;
        }
        if !self.local_boot_id.is_empty() {
            Some(self.local_static_info.clone())
        } else {
            Some(collect_static_info())
        }
    }

    pub(crate) async fn sample_local_metrics(
        &self,
        nic_filter: Option<&[String]>,
        include_disks: bool,
        include_nics: bool,
    ) -> probe_core::ResourceMetrics {
        let mut sampler = self.local_cpu_sampler.lock().await;
        collect_resource_metrics(&mut sampler, nic_filter, include_disks, include_nics).await
    }

    pub(crate) fn spawn_local_task(self: &Arc<Self>, task_id: String, task: TaskType) {
        let cfg = self.cached_config();
        let boot_id = self.local_boot_id();
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let is_speedtest = matches!(task, TaskType::Speedtest { .. });
        if is_speedtest {
            let acquired = if let Ok(mut g) = self.local_task_cancels.lock() {
                if g.values().any(|(st, _)| *st) {
                    false
                } else {
                    g.insert(task_id.clone(), (true, cancel_tx.clone()));
                    true
                }
            } else {
                false
            };
            if !acquired {
                let st = Arc::clone(self);
                let tid = task_id.clone();
                tokio::spawn(async move {
                    if let Some(probe_db) = st.db_opt() {
                        let now = unix_now_secs();
                        let t = tid.clone();
                        let _ = probe_db
                            .call("fail duplicate local speedtest", move |conn| {
                                conn.execute(
                                    "UPDATE probe_tasks SET state='failed', message='已有测速进行中', updated_at=?2
                                     WHERE task_id=?1 AND server_id='local-hub' AND state IN ('pending','dispatched','running')",
                                    params![t, now],
                                )
                            })
                            .await;
                    }
                    st.notify_task(&tid);
                });
                return;
            }
        } else if let Ok(mut g) = self.local_task_cancels.lock() {
            g.insert(task_id.clone(), (false, cancel_tx.clone()));
        }

        let st = Arc::clone(self);
        let mut shutdown_rx = self.subscribe_shutdown();
        tokio::spawn(async move {
            let mut item = match task {
                TaskType::NetQuality => {
                    let fut = run_net_quality_round(
                        &cfg.enabled_net_targets,
                        cfg.intervals.net_quality_packets,
                        cancel_rx.clone(),
                    );
                    tokio::pin!(fut);
                    let round = tokio::select! {
                        r = &mut fut => Some(r),
                        _ = shutdown_rx.changed() => {
                            let _ = cancel_tx.send(true);
                            None
                        }
                    };
                    let mut it = empty_report_item(&boot_id, round.as_ref().map_or_else(unix_now_secs, |r| r.ts));
                    if let Some(r) = round {
                        let cancelled = *cancel_rx.borrow();
                        it.net_quality_round = Some(r);
                        it.task_update = Some(TaskUpdate {
                            task_id: task_id.clone(),
                            state: if cancelled { TaskState::Cancelled } else { TaskState::Completed },
                            message: None,
                        });
                    } else {
                        it.task_update = Some(TaskUpdate {
                            task_id: task_id.clone(),
                            state: TaskState::Cancelled,
                            message: Some("服务停止".to_owned()),
                        });
                    }
                    it
                }
                TaskType::PublicIp => {
                    let obs = tokio::select! {
                        o = detect_public_ips() => Some(o),
                        _ = shutdown_rx.changed() => None,
                    };
                    let mut it = empty_report_item(&boot_id, unix_now_secs());
                    if let Some(o) = obs {
                        it.public_ips = Some(o);
                        it.task_update = Some(TaskUpdate {
                            task_id: task_id.clone(),
                            state: TaskState::Completed,
                            message: None,
                        });
                    } else {
                        it.task_update = Some(TaskUpdate {
                            task_id: task_id.clone(),
                            state: TaskState::Cancelled,
                            message: Some("服务停止".to_owned()),
                        });
                    }
                    it
                }
                TaskType::ServiceCheck {
                    service_id,
                    ip_version,
                } => {
                    let fut = run_service_checks(
                        &cfg.enabled_services,
                        service_id.as_deref(),
                        ip_version,
                        cancel_rx.clone(),
                    );
                    tokio::pin!(fut);
                    let checks = tokio::select! {
                        c = &mut fut => Some(c),
                        _ = shutdown_rx.changed() => {
                            let _ = cancel_tx.send(true);
                            None
                        }
                    };
                    let mut it = empty_report_item(&boot_id, unix_now_secs());
                    if let Some(c) = checks {
                        let cancelled = *cancel_rx.borrow();
                        it.service_checks = Some(c);
                        it.task_update = Some(TaskUpdate {
                            task_id: task_id.clone(),
                            state: if cancelled { TaskState::Cancelled } else { TaskState::Completed },
                            message: None,
                        });
                    } else {
                        it.task_update = Some(TaskUpdate {
                            task_id: task_id.clone(),
                            state: TaskState::Cancelled,
                            message: Some("服务停止".to_owned()),
                        });
                    }
                    it
                }
                TaskType::Speedtest { preset } => {
                    let fut = run_manual_speedtest(task_id.clone(), preset, cancel_rx.clone());
                    tokio::pin!(fut);
                    let result = tokio::select! {
                        r = &mut fut => r,
                        _ = shutdown_rx.changed() => {
                            let _ = cancel_tx.send(true);
                            fut.await
                        }
                    };
                    let tstate = match result.status.as_str() {
                        "cancelled" => TaskState::Cancelled,
                        "failed" => TaskState::Failed,
                        _ => TaskState::Completed,
                    };
                    let msg = result.error.clone();
                    let mut it = empty_report_item(&boot_id, unix_now_secs());
                    it.speedtest_result = Some(result);
                    it.task_update = Some(TaskUpdate {
                        task_id: task_id.clone(),
                        state: tstate,
                        message: msg,
                    });
                    it
                }
                TaskType::CollectMetrics => {
                    // Handled synchronously in trigger_task_handler.
                    return;
                }
            };
            if let Ok(mut g) = st.local_task_cancels.lock() {
                g.remove(&task_id);
            }
            if item.static_info.is_none() {
                item.static_info = st.take_local_static_info();
            }
            ingest_local_item(&st, item).await;
            st.notify_task(&task_id);
        });
    }

    pub(crate) fn inflight_ip_families(&self, server_id: &str) -> Vec<u8> {
        let Ok(set) = self.ip_inflight.lock() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if set.contains(&(server_id.to_owned(), 4)) {
            out.push(4);
        }
        if set.contains(&(server_id.to_owned(), 6)) {
            out.push(6);
        }
        out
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
            state.notify_ip(&server_id);
        });
        true
    }
}

fn empty_static_info() -> StaticInfo {
    StaticInfo {
        hostname: String::new(),
        os_name: String::new(),
        os_id: String::new(),
        os_version: String::new(),
        kernel: String::new(),
        arch: String::new(),
        virtualization: String::new(),
        cpu_model: String::new(),
        cpu_cores: 0,
        mem_total_bytes: 0,
        swap_total_bytes: 0,
        boot_id: String::new(),
        primary_nics: Vec::new(),
    }
}

pub(crate) fn empty_report_item(boot_id: &str, ts: i64) -> ReportItem {
    ReportItem {
        report_id: new_id(),
        ts,
        boot_id: boot_id.to_owned(),
        static_info: None,
        metrics: None,
        traffic_sample: None,
        disk_sample: None,
        net_quality_round: None,
        public_ips: None,
        service_checks: None,
        speedtest_result: None,
        task_update: None,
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
/// Skips all writes when no active tasks exist.
pub(crate) fn expire_stale_tasks(conn: &Connection, now: i64) -> rusqlite::Result<usize> {
    let has_active: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM probe_tasks WHERE state IN ('pending','dispatched','running'))",
        [],
        |r| r.get(0),
    )?;
    if !has_active {
        return Ok(0);
    }
    let (st_pend_ttl, st_run_ttl, other_pend_ttl, other_run_ttl) = task_ttls();
    conn.execute(
        "UPDATE probe_tasks
         SET state='failed',
             message=CASE
                 WHEN state='pending' AND task_json LIKE '%\"type\":\"speedtest\"%' THEN '任务超时未下发'
                 WHEN state IN ('dispatched','running') AND task_json LIKE '%\"type\":\"speedtest\"%' THEN '测速超时'
                 WHEN state='pending' THEN '任务超时未下发'
                 ELSE '执行超时'
             END,
             updated_at=?1
         WHERE (state='pending' AND task_json LIKE '%\"type\":\"speedtest\"%' AND created_at < ?2)
            OR (state IN ('dispatched','running') AND task_json LIKE '%\"type\":\"speedtest\"%' AND updated_at < ?3)
            OR (state='pending' AND task_json NOT LIKE '%\"type\":\"speedtest\"%' AND created_at < ?4)
            OR (state IN ('dispatched','running') AND task_json NOT LIKE '%\"type\":\"speedtest\"%' AND updated_at < ?5)",
        params![
            now,
            now - st_pend_ttl,
            now - st_run_ttl,
            now - other_pend_ttl,
            now - other_run_ttl
        ],
    )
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
        let (cfg, pending_rows) = probe_db
            .call("initialize probe runtime state", move |conn| {
                ensure_local_server(conn)?;
                conn.execute(
                    "UPDATE probe_tasks SET state='failed', message='服务重启，任务已中止', updated_at=?1
                     WHERE state IN ('dispatched','running')
                        OR (state='pending' AND task_json LIKE '%\"type\":\"speedtest\"%')",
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
                Ok((cfg, rows))
            })
            .await?;

        state.set_cached_config(cfg);
        state.refresh_key_health().await;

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

        let shutdown_tx = state.shutdown_tx.clone();
        let shutdown_rx = state.subscribe_shutdown();

        let mut handles = Vec::new();
        handles.push(tokio::spawn(maintenance_loop(
            Arc::clone(&state),
            shutdown_rx.clone(),
        )));

        let auto_disabled =
            std::env::var_os("PERSONAL_HUB_PROBE_DISABLE_AUTO").is_some_and(|v| v == "1");
        if !auto_disabled {
            handles.push(tokio::spawn(local_collector_loop(
                Arc::clone(&state),
                shutdown_rx.clone(),
            )));
            handles.push(tokio::spawn(ip_scheduler_loop(
                Arc::clone(&state),
                shutdown_rx,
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

async fn local_collector_loop(state: Arc<ProbeState>, mut shutdown_rx: watch::Receiver<bool>) {
    let boot_id = state.local_boot_id();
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
        let cfg = state.cached_config();
        let now = Instant::now();

        let metrics_due = now >= next_metrics;
        let traffic_due =
            now >= next_traffic || (metrics_due && next_traffic <= now + Duration::from_secs(1));
        let disk_due = now >= next_disk
            || !state.local_static_sent.load(Ordering::Relaxed)
            || (metrics_due && next_disk <= now + Duration::from_secs(1));
        let mut reported = false;

        if metrics_due {
            let metrics = state
                .sample_local_metrics(cfg.nic_filter.as_deref(), disk_due, traffic_due)
                .await;
            let mut item = empty_report_item(&boot_id, unix_now_secs());
            item.static_info = state.take_local_static_info();
            item.metrics = Some(metrics);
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
            let mut item = empty_report_item(&boot_id, unix_now_secs());
            if traffic_due {
                item.traffic_sample = Some(collect_traffic_sample(cfg.nic_filter.as_deref()));
            }
            if disk_due {
                item.disk_sample = Some(collect_disk_sample());
            }
            ingest_local_item(&state, item).await;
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
                let mut item = empty_report_item(&b, round.ts);
                item.net_quality_round = Some(round);
                ingest_local_item(&st, item).await;
            });
            last_net = Some(now);
            next_net = now + Duration::from_secs(cfg.intervals.net_quality_interval_secs);
        }

        if now >= next_ip {
            let st = Arc::clone(&state);
            let b = boot_id.clone();
            tokio::spawn(async move {
                let obs = detect_public_ips().await;
                let mut item = empty_report_item(&b, unix_now_secs());
                item.public_ips = Some(obs);
                ingest_local_item(&st, item).await;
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
                let mut item = empty_report_item(&b, unix_now_secs());
                item.service_checks = Some(checks);
                ingest_local_item(&st, item).await;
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
                let new_cfg = state.cached_config();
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
            _ = tokio::time::sleep(sleep_dur) => {}
        }
    }
}

async fn ingest_local_item(state: &Arc<ProbeState>, item: ReportItem) {
    let Some(probe_db) = state.db_opt() else {
        return;
    };
    let tz = if item.metrics.is_some() || item.traffic_sample.is_some() {
        state.hub_time_zone().await
    } else {
        chrono_tz::Asia::Hong_Kong
    };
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
            for tid in outcome.updated_task_ids {
                state.notify_task(&tid);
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
        let cfg = state.cached_config();
        let now = unix_now_secs();
        let risk_cutoff = now - cfg.intervals.ip_risk_interval_secs as i64;
        let meta_cutoff = now - cfg.intervals.ip_meta_interval_secs as i64;
        let candidates = probe_db
            .call("find stale ip quality entries", move |conn| {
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
