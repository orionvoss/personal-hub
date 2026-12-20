//! Shared probe runtime state, cached config/tasks, key health, and event channels.

use crate::core::{dates, http::ApiError, storage::Database};
use crate::modules::probe::{
    ip_quality::{IpRefreshScope, refresh_server_ip_quality},
    secrets::ProbeSecrets,
    storage::ProbeDb,
};
use chrono_tz::Tz;
use probe_core::{
    AgentConfig, PendingTask, ReportItem, StaticInfo, TaskState, TaskType, TaskUpdate,
    loopback_test_enabled,
    net_quality::run_net_quality_round,
    public_ip::detect_public_ips,
    random_hex,
    services::run_service_checks,
    speedtest::run_manual_speedtest,
    sysinfo::{CpuSampler, collect_resource_metrics, collect_static_info, read_boot_id},
    unix_now_secs,
};
use rusqlite::params;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::sync::{Notify, broadcast, watch};
use tracing::warn;

const CANCEL_CACHE_TTL_SECS: i64 = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyHealth {
    KeyUnavailable,
    DbUnavailable,
    CheckFailed,
    NoKeys,
    Ok {
        configured: usize,
    },
    Undecryptable {
        configured: usize,
        undecryptable: usize,
    },
}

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
    key_health: Mutex<KeyHealth>,
    pub(crate) auto_disabled: bool,
    task_cache: Mutex<TaskCache>,
    config_watch: watch::Sender<i64>,
    shutdown_tx: watch::Sender<bool>,
    task_events: broadcast::Sender<String>,
    ip_events: broadcast::Sender<String>,
    local_cpu_sampler: tokio::sync::Mutex<CpuSampler>,
    local_boot_id: String,
    local_static_info: StaticInfo,
    pub(super) local_static_sent: AtomicBool,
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
        let initial_health = if secrets.is_ok() {
            KeyHealth::NoKeys
        } else {
            KeyHealth::KeyUnavailable
        };
        Self {
            probe_db: Mutex::new(Ok(probe_db)),
            main_db,
            secrets,
            key_health: Mutex::new(initial_health),
            auto_disabled,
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
            key_health: Mutex::new(KeyHealth::DbUnavailable),
            auto_disabled: true,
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
        self.set_key_health(KeyHealth::DbUnavailable);
    }

    pub(crate) fn release_db(&self) {
        if let Ok(mut g) = self.probe_db.lock() {
            *g = Err("probe_db_unavailable");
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

    fn set_key_health(&self, status: KeyHealth) {
        if let Ok(mut g) = self.key_health.lock() {
            *g = status;
        }
    }

    pub(crate) fn health_json(&self) -> Value {
        let status = self
            .key_health
            .lock()
            .map(|g| *g)
            .unwrap_or(KeyHealth::CheckFailed);
        let (key_ok, key_status, key_error, undecryptable) = match status {
            KeyHealth::KeyUnavailable => (false, "key_unavailable", self.key_error(), 0),
            KeyHealth::DbUnavailable => (false, "db_unavailable", Some("probe_db_unavailable"), 0),
            KeyHealth::CheckFailed => (
                false,
                "check_failed",
                Some("probe_key_health_check_failed"),
                0,
            ),
            KeyHealth::NoKeys => (true, "no_keys", None, 0),
            KeyHealth::Ok { .. } => (true, "ok", None, 0),
            KeyHealth::Undecryptable { undecryptable, .. } => {
                (false, "undecryptable", None, undecryptable)
            }
        };
        json!({
            "db_ok": self.db_opt().is_some(),
            "key_ok": key_ok,
            "key_status": key_status,
            "key_error": key_error,
            "undecryptable_keys": undecryptable,
        })
    }

    pub(crate) async fn refresh_key_health(&self) {
        let Some(secrets) = self.secrets_opt() else {
            self.set_key_health(KeyHealth::KeyUnavailable);
            return;
        };
        let Some(probe_db) = self.db_opt() else {
            self.set_key_health(KeyHealth::DbUnavailable);
            return;
        };
        let rows = match probe_db
            .call("load probe api key envelopes for health", |conn| {
                let mut stmt =
                    conn.prepare("SELECT provider, encrypted_value FROM probe_api_keys")?;
                let out = stmt
                    .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(out)
            })
            .await
        {
            Ok(rows) => rows,
            Err(err) => {
                warn!(error = %err, "failed to refresh probe api key health");
                self.set_key_health(KeyHealth::CheckFailed);
                return;
            }
        };
        let configured = rows.len();
        if configured == 0 {
            self.set_key_health(KeyHealth::NoKeys);
            return;
        }
        let mut undecryptable = 0usize;
        for (prov, enc) in rows {
            if secrets.open(&prov, &enc).is_err() {
                undecryptable += 1;
            }
        }
        if undecryptable > 0 {
            self.set_key_health(KeyHealth::Undecryptable {
                configured,
                undecryptable,
            });
        } else {
            self.set_key_health(KeyHealth::Ok { configured });
        }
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

    pub(super) fn shutdown_tx_clone(&self) -> watch::Sender<bool> {
        self.shutdown_tx.clone()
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

    pub(crate) async fn hub_time_zone(&self) -> Result<Tz, String> {
        self.main_db
            .call("read hub time zone for probe", |conn| {
                let tx = conn.unchecked_transaction()?;
                dates::hub_zone(&tx).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        0,
                        rusqlite::types::Type::Text,
                        e.into(),
                    )
                })
            })
            .await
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
            .and_then(|c| {
                c.agent_waiters
                    .get(server_id)
                    .map(|(g, _)| *g == generation)
            })
            .unwrap_or(false)
    }

    pub(crate) fn enqueue_remote_task(&self, server_id: &str, pending: PendingTask) {
        let waiter = if let Ok(mut cache) = self.task_cache.lock() {
            cache
                .pending_by_server
                .entry(server_id.to_owned())
                .or_default()
                .push(pending);
            cache
                .agent_waiters
                .get(server_id)
                .map(|(_, n)| Arc::clone(n))
        } else {
            None
        };
        if let Some(n) = waiter {
            n.notify_one();
        }
    }

    pub(crate) fn requeue_remote_tasks(&self, server_id: &str, tasks: Vec<PendingTask>) {
        if tasks.is_empty() {
            return;
        }
        let waiter = if let Ok(mut cache) = self.task_cache.lock() {
            let entry = cache
                .pending_by_server
                .entry(server_id.to_owned())
                .or_default();
            let mut merged = tasks;
            merged.append(entry);
            *entry = merged;
            cache
                .agent_waiters
                .get(server_id)
                .map(|(_, n)| Arc::clone(n))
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
            entry.retain(|(id, ts)| {
                id != task_id && now.saturating_sub(*ts) <= CANCEL_CACHE_TTL_SECS
            });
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
                        if let Err(err) = probe_db
                            .call("fail duplicate local speedtest", move |conn| {
                                conn.execute(
                                    "UPDATE probe_tasks SET state='failed', message='已有测速进行中', updated_at=?2
                                     WHERE task_id=?1 AND server_id='local-hub' AND state IN ('pending','dispatched','running')",
                                    params![t, now],
                                )
                            })
                            .await
                        {
                            warn!(task_id = %tid, error = %err, "failed to record duplicate local speedtest");
                        }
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
                    let mut it = empty_report_item(
                        &boot_id,
                        round.as_ref().map_or_else(unix_now_secs, |r| r.ts),
                    );
                    if let Some(r) = round {
                        let cancelled = *cancel_rx.borrow();
                        it.net_quality_round = Some(r);
                        it.task_update = Some(TaskUpdate {
                            task_id: task_id.clone(),
                            state: if cancelled {
                                TaskState::Cancelled
                            } else {
                                TaskState::Completed
                            },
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
                            state: if cancelled {
                                TaskState::Cancelled
                            } else {
                                TaskState::Completed
                            },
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
                TaskType::CollectMetrics => return,
            };
            if let Ok(mut g) = st.local_task_cancels.lock() {
                g.remove(&task_id);
            }
            if item.static_info.is_none() {
                item.static_info = st.take_local_static_info();
            }
            super::loops::ingest_local_item(&st, item).await;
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
        report_id: random_hex(12).unwrap_or_else(|_| format!("{:x}", probe_core::unix_now_ms())),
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
pub(crate) fn expire_stale_tasks(conn: &rusqlite::Connection, now: i64) -> rusqlite::Result<usize> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::probe::secrets::ProbeSecrets;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[tokio::test]
    async fn refresh_key_health_reports_check_failed_on_db_error() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("phub-probe-health-{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        let main_db = Arc::new(Database::open(dir.join("main.sqlite3")).await.unwrap());
        let probe_db = Arc::new(ProbeDb::open(dir.join("probe.sqlite3")).await.unwrap());
        let secrets = ProbeSecrets::load_or_create(&dir.join(".probe.key")).unwrap();
        let state = ProbeState::new(Arc::clone(&probe_db), main_db, Ok(Arc::new(secrets)));

        state.refresh_key_health().await;
        assert_eq!(state.health_json()["key_ok"], true);
        assert_eq!(state.health_json()["key_status"], "no_keys");

        probe_db
            .call("drop table for health check failure test", |conn| {
                conn.execute("DROP TABLE probe_api_keys", [])
            })
            .await
            .unwrap();
        state.refresh_key_health().await;
        let h = state.health_json();
        assert_eq!(h["key_ok"], false);
        assert_eq!(h["key_status"], "check_failed");
        assert_eq!(h["key_error"], "probe_key_health_check_failed");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
