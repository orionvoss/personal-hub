//! Main low-resource agent scheduling loop with independent interval tracking,
//! stagger, single-flight guards, offline spool, piggybacked task delivery, and backoff.

use crate::{config::AgentFileConfig, spool::ReportSpool};
use probe_core::{
    AGENT_VERSION, AgentConfig, MAX_REPORT_BATCH_ITEMS, MAX_REPORT_BODY_BYTES, PendingTask,
    ReportAck, ReportBatch, ReportItem, TaskState, TaskType, TaskUpdate, TasksPollResponse,
    net_quality::run_net_quality_round,
    public_ip::detect_public_ips,
    random_hex, read_bounded_body,
    services::run_service_checks,
    speedtest::run_manual_speedtest,
    stagger_offset_secs,
    sysinfo::{
        CpuSampler, collect_disk_sample, collect_resource_metrics, collect_static_info,
        collect_traffic_sample, read_boot_id,
    },
    unix_now_secs,
};
use std::{
    collections::HashMap,
    path::PathBuf,
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, watch};
use tracing::{info, warn};

const REPORT_TIMEOUT: Duration = Duration::from_secs(15);
const POLL_IDLE_MAX_SECS: u64 = 60;
const POLL_LONG_SECS: u64 = 25;
const POLL_TASK_SECS: u64 = 10;
const POLL_SPEEDTEST_SECS: u64 = 3;
const MAX_BACKOFF_SECS: u64 = 120;
const SPEEDTEST_MAX_QUEUE_AGE_SECS: i64 = 120;

enum CollectorEvent {
    NetQuality {
        task_id: Option<String>,
        round: probe_core::NetQualityRound,
    },
    PublicIp {
        task_id: Option<String>,
        obs: probe_core::PublicIpObservation,
    },
    Services {
        task_id: Option<String>,
        checks: Vec<probe_core::ServiceCheckResult>,
    },
    Speedtest {
        task_id: String,
        result: probe_core::SpeedtestResult,
    },
    TaskFailed {
        task_id: String,
        kind: &'static str,
        message: String,
    },
}

struct Schedule {
    last_metrics: Option<Instant>,
    last_traffic: Option<Instant>,
    last_heartbeat: Option<Instant>,
    last_disk: Option<Instant>,
    last_net: Option<Instant>,
    last_ip: Option<Instant>,
    last_svc: Option<Instant>,
    next_metrics: Instant,
    next_traffic: Instant,
    next_heartbeat: Instant,
    next_disk: Instant,
    next_net: Instant,
    next_ip: Instant,
    next_svc: Instant,
}

impl Schedule {
    fn new(now: Instant, server_id: &str, fast_test: bool) -> Self {
        let net_stagger = stagger_offset_secs(server_id, "net", 300).min(60);
        let svc_stagger = stagger_offset_secs(server_id, "svc", 1800).min(120);
        let disk_stagger = stagger_offset_secs(server_id, "disk", 300).min(60);
        Self {
            last_metrics: None,
            last_traffic: None,
            last_heartbeat: None,
            last_disk: None,
            last_net: None,
            last_ip: None,
            last_svc: None,
            next_metrics: now,
            next_traffic: now,
            next_heartbeat: now,
            next_disk: now + Duration::from_secs(disk_stagger.min(5)),
            next_net: now + Duration::from_secs(if fast_test { 2 } else { 30 + net_stagger }),
            next_ip: now + Duration::from_secs(5),
            next_svc: now + Duration::from_secs(60 + svc_stagger),
        }
    }

    fn pull(last: Option<Instant>, interval_secs: u64, now: Instant) -> Instant {
        match last {
            Some(prev) => (prev + Duration::from_secs(interval_secs)).max(now),
            None => now,
        }
    }

    fn recompute_for_config(&mut self, cfg: &AgentConfig, now: Instant) {
        let iv = &cfg.intervals;
        self.next_metrics = Self::pull(self.last_metrics, iv.resource_interval_secs.max(1), now);
        self.next_traffic = Self::pull(self.last_traffic, iv.traffic_interval_secs.max(1), now);
        self.next_heartbeat =
            Self::pull(self.last_heartbeat, iv.heartbeat_interval_secs.max(1), now);
        if self.last_disk.is_some() {
            self.next_disk = Self::pull(self.last_disk, iv.disk_interval_secs.max(1), now);
        }
        if self.last_net.is_some() {
            self.next_net = Self::pull(self.last_net, iv.net_quality_interval_secs, now);
        }
        if self.last_ip.is_some() {
            self.next_ip = Self::pull(self.last_ip, iv.public_ip_interval_secs, now);
        }
        if self.last_svc.is_some() {
            self.next_svc = Self::pull(self.last_svc, iv.services_interval_secs, now);
        }
    }
}

fn build_http_client() -> Result<reqwest::Client, String> {
    let mut cb = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(format!("personal-hub-agent/{AGENT_VERSION}"));
    if crate::config::allow_insecure_loopback() {
        cb = cb.no_proxy();
    }
    cb.build()
        .map_err(|e| format!("cannot initialize HTTP client: {e}"))
}

fn make_url(base: &str, path: &str) -> String {
    format!("{}{}", base.trim_end_matches('/'), path)
}

fn new_report_id() -> String {
    random_hex(12).unwrap_or_else(|_| format!("{:x}", probe_core::unix_now_ms()))
}

fn empty_item(boot_id: &str, ts: i64) -> ReportItem {
    ReportItem {
        report_id: new_report_id(),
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

struct TaskStateTracker {
    running_net: bool,
    running_ip: bool,
    running_svc: bool,
    active_speedtest: Option<(String, watch::Sender<bool>)>,
    completed_task_ids: HashMap<String, Instant>,
    cancelled_task_ids: HashMap<String, Instant>,
}

impl TaskStateTracker {
    fn new() -> Self {
        Self {
            running_net: false,
            running_ip: false,
            running_svc: false,
            active_speedtest: None,
            completed_task_ids: HashMap::new(),
            cancelled_task_ids: HashMap::new(),
        }
    }

    fn any_running(&self) -> bool {
        self.running_net || self.running_ip || self.running_svc
    }

    fn apply_cancellations(&mut self, ids: Vec<String>) {
        self.cancelled_task_ids
            .retain(|_, seen| seen.elapsed() < Duration::from_secs(300));
        for cid in ids {
            self.cancelled_task_ids.insert(cid.clone(), Instant::now());
            if let Some((active_id, tx)) = &self.active_speedtest
                && active_id == &cid
            {
                let _ = tx.send(true);
            }
        }
    }

    fn handle_event(&mut self, ev: CollectorEvent, spool: &mut ReportSpool, boot_id: &str) {
        match ev {
            CollectorEvent::NetQuality { task_id, round } => {
                self.running_net = false;
                let mut item = empty_item(boot_id, round.ts);
                item.net_quality_round = Some(round);
                item.task_update = task_id.map(|id| TaskUpdate {
                    task_id: id,
                    state: TaskState::Completed,
                    message: None,
                });
                spool.push(item);
            }
            CollectorEvent::PublicIp { task_id, obs } => {
                self.running_ip = false;
                let mut item = empty_item(boot_id, unix_now_secs());
                item.public_ips = Some(obs);
                item.task_update = task_id.map(|id| TaskUpdate {
                    task_id: id,
                    state: TaskState::Completed,
                    message: None,
                });
                spool.push(item);
            }
            CollectorEvent::Services { task_id, checks } => {
                self.running_svc = false;
                let mut item = empty_item(boot_id, unix_now_secs());
                item.service_checks = Some(checks);
                item.task_update = task_id.map(|id| TaskUpdate {
                    task_id: id,
                    state: TaskState::Completed,
                    message: None,
                });
                spool.push(item);
            }
            CollectorEvent::Speedtest { task_id, result } => {
                self.active_speedtest = None;
                let state = match result.status.as_str() {
                    "cancelled" => TaskState::Cancelled,
                    "failed" => TaskState::Failed,
                    _ => TaskState::Completed,
                };
                let msg = result.error.clone();
                let mut item = empty_item(boot_id, unix_now_secs());
                item.speedtest_result = Some(result);
                item.task_update = Some(TaskUpdate {
                    task_id,
                    state,
                    message: msg,
                });
                spool.push(item);
            }
            CollectorEvent::TaskFailed {
                task_id,
                kind,
                message,
            } => {
                match kind {
                    "net" => self.running_net = false,
                    "ip" => self.running_ip = false,
                    "svc" => self.running_svc = false,
                    _ => {}
                }
                let mut item = empty_item(boot_id, unix_now_secs());
                item.task_update = Some(TaskUpdate {
                    task_id,
                    state: TaskState::Failed,
                    message: Some(message),
                });
                spool.push(item);
            }
        }
    }
}

pub async fn run_agent(
    cfg: AgentFileConfig,
    spool_path: PathBuf,
    mut shutdown_rx: watch::Receiver<bool>,
) -> Result<(), String> {
    let client = build_http_client()?;
    let mut spool = ReportSpool::load(spool_path);
    let mut runtime_cfg = AgentConfig::default();
    let fast_test = crate::config::allow_insecure_loopback();
    let test_poll_override = if fast_test {
        std::env::var("PERSONAL_HUB_AGENT_POLL_SECS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|v| *v >= 1 && *v <= 60)
    } else {
        None
    };
    let initial_backoff = if fast_test {
        std::env::var("PERSONAL_HUB_AGENT_BACKOFF_SECS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|v| *v >= 1 && *v <= 60)
            .unwrap_or(10)
    } else {
        10
    };

    let boot_id = read_boot_id();
    let static_info = collect_static_info();
    let mut cpu_sampler = CpuSampler::new();
    let mut sched = Schedule::new(Instant::now(), &cfg.server_id, fast_test);
    let mut next_poll = Instant::now() + Duration::from_secs(2);
    let mut short_poll_fallback = false;
    let mut backoff_secs = 0u64;
    let mut auth_rejected = false;
    let mut sent_static_info = false;
    let mut pending_flush = !spool.is_empty();
    let mut tracker = TaskStateTracker::new();
    let (ev_tx, mut ev_rx) = mpsc::channel::<CollectorEvent>(16);

    info!(
        server_id = %cfg.server_id,
        version = AGENT_VERSION,
        spooled_items = spool.len(),
        "personal-hub-agent started"
    );

    loop {
        if *shutdown_rx.borrow() {
            break;
        }

        // 1. Drain completed async collector events.
        while let Ok(ev) = ev_rx.try_recv() {
            tracker.handle_event(ev, &mut spool, &boot_id);
            pending_flush = true;
        }

        let now = Instant::now();

        // 2. Resource, traffic, and disk collection (independently scheduled, coalesced when due together).
        let metrics_due = now >= sched.next_metrics;
        let traffic_due = now >= sched.next_traffic
            || (metrics_due && sched.next_traffic <= now + Duration::from_secs(1));
        let disk_due = now >= sched.next_disk
            || !sent_static_info
            || (metrics_due && sched.next_disk <= now + Duration::from_secs(1));
        if metrics_due {
            let metrics = collect_resource_metrics(
                &mut cpu_sampler,
                runtime_cfg.nic_filter.as_deref(),
                disk_due,
                traffic_due,
            )
            .await;
            let mut item = empty_item(&boot_id, unix_now_secs());
            if !sent_static_info {
                item.static_info = Some(static_info.clone());
                sent_static_info = true;
            }
            item.metrics = Some(metrics);
            spool.push(item);
            pending_flush = true;
            let after = Instant::now();
            sched.last_metrics = Some(after);
            sched.next_metrics =
                after + Duration::from_secs(runtime_cfg.intervals.resource_interval_secs.max(1));
            if traffic_due {
                sched.last_traffic = Some(after);
                sched.next_traffic =
                    after + Duration::from_secs(runtime_cfg.intervals.traffic_interval_secs.max(1));
            }
            if disk_due {
                sched.last_disk = Some(after);
                sched.next_disk =
                    after + Duration::from_secs(runtime_cfg.intervals.disk_interval_secs.max(1));
            }
        } else if traffic_due || disk_due {
            let mut item = empty_item(&boot_id, unix_now_secs());
            if traffic_due {
                item.traffic_sample =
                    Some(collect_traffic_sample(runtime_cfg.nic_filter.as_deref()));
            }
            if disk_due {
                item.disk_sample = Some(collect_disk_sample());
            }
            spool.push(item);
            pending_flush = true;
            let after = Instant::now();
            if traffic_due {
                sched.last_traffic = Some(after);
                sched.next_traffic =
                    after + Duration::from_secs(runtime_cfg.intervals.traffic_interval_secs.max(1));
            }
            if disk_due {
                sched.last_disk = Some(after);
                sched.next_disk =
                    after + Duration::from_secs(runtime_cfg.intervals.disk_interval_secs.max(1));
            }
        }

        // 3. Scheduled background collectors (skip auto probes in test when disabled).
        let auto_probes_disabled =
            std::env::var_os("PERSONAL_HUB_PROBE_DISABLE_AUTO").is_some_and(|v| v == "1");
        if !auto_probes_disabled {
            if now >= sched.next_net && !tracker.running_net {
                tracker.running_net = true;
                let targets = runtime_cfg.enabled_net_targets.clone();
                let packets = runtime_cfg.intervals.net_quality_packets;
                let cancel = shutdown_rx.clone();
                let tx = ev_tx.clone();
                tokio::spawn(async move {
                    let round = run_net_quality_round(&targets, packets, cancel).await;
                    let _ = tx
                        .send(CollectorEvent::NetQuality {
                            task_id: None,
                            round,
                        })
                        .await;
                });
                sched.last_net = Some(now);
                sched.next_net =
                    now + Duration::from_secs(runtime_cfg.intervals.net_quality_interval_secs);
            }

            if now >= sched.next_ip && !tracker.running_ip {
                tracker.running_ip = true;
                let tx = ev_tx.clone();
                tokio::spawn(async move {
                    let obs = detect_public_ips().await;
                    let _ = tx
                        .send(CollectorEvent::PublicIp { task_id: None, obs })
                        .await;
                });
                sched.last_ip = Some(now);
                sched.next_ip =
                    now + Duration::from_secs(runtime_cfg.intervals.public_ip_interval_secs);
            }

            if now >= sched.next_svc && !tracker.running_svc {
                tracker.running_svc = true;
                let services = runtime_cfg.enabled_services.clone();
                let cancel = shutdown_rx.clone();
                let tx = ev_tx.clone();
                tokio::spawn(async move {
                    let checks = run_service_checks(&services, None, None, cancel).await;
                    let _ = tx
                        .send(CollectorEvent::Services {
                            task_id: None,
                            checks,
                        })
                        .await;
                });
                sched.last_svc = Some(now);
                sched.next_svc =
                    now + Duration::from_secs(runtime_cfg.intervals.services_interval_secs);
            }
        }

        let poll_interval = if tracker.active_speedtest.is_some() {
            POLL_SPEEDTEST_SECS
        } else if tracker.any_running() {
            test_poll_override.unwrap_or(POLL_TASK_SECS)
        } else {
            test_poll_override.unwrap_or_else(|| {
                runtime_cfg
                    .intervals
                    .heartbeat_interval_secs
                    .min(POLL_IDLE_MAX_SECS)
            })
        };

        let mut flushed_ok = false;

        // 4. Flush pending reports (also receives piggybacked config/tasks/cancellations).
        if pending_flush
            && !spool.is_empty()
            && (backoff_secs == 0 || (!auth_rejected && now >= next_poll))
        {
            let mut piggy_pending = Vec::new();
            let mut piggy_cancelled = Vec::new();
            let mut server_time = unix_now_secs();
            match flush_spool(
                &client,
                &cfg,
                &mut spool,
                &mut runtime_cfg,
                &mut sched,
                &mut piggy_pending,
                &mut piggy_cancelled,
                &mut server_time,
            )
            .await
            {
                FlushOutcome::Ok => {
                    flushed_ok = true;
                    pending_flush = !spool.is_empty();
                    backoff_secs = 0;
                    auth_rejected = false;
                    let after = Instant::now();
                    sched.last_heartbeat = Some(after);
                    sched.next_heartbeat = after
                        + Duration::from_secs(runtime_cfg.intervals.heartbeat_interval_secs.max(1));
                    next_poll = if short_poll_fallback {
                        after + Duration::from_secs(poll_interval)
                    } else {
                        after + Duration::from_millis(100)
                    };
                    let _ = spool.persist_if_dirty();
                    tracker.apply_cancellations(piggy_cancelled);
                    let had_pending = !piggy_pending.is_empty();
                    dispatch_pending_batch(
                        piggy_pending,
                        server_time,
                        &runtime_cfg,
                        &mut cpu_sampler,
                        &mut spool,
                        &mut tracker,
                        &shutdown_rx,
                        &ev_tx,
                        &boot_id,
                        &mut pending_flush,
                    )
                    .await;
                    if had_pending && pending_flush && !spool.is_empty() {
                        continue;
                    }
                }
                FlushOutcome::Unauthorized => {
                    auth_rejected = true;
                    backoff_secs = 60;
                    warn!("server rejected agent credential (401); backing off 60s");
                    let _ = spool.persist_if_dirty();
                    next_poll = Instant::now() + Duration::from_secs(backoff_secs);
                }
                FlushOutcome::Transient(msg) => {
                    if !piggy_cancelled.is_empty() {
                        tracker.apply_cancellations(piggy_cancelled);
                    }
                    backoff_secs = if backoff_secs == 0 {
                        initial_backoff
                    } else {
                        (backoff_secs * 2).min(MAX_BACKOFF_SECS)
                    };
                    warn!(backoff_secs, error = %msg, "report upload failed; retaining in bounded spool");
                    let _ = spool.persist_if_dirty();
                    next_poll = Instant::now() + Duration::from_secs(backoff_secs);
                }
            }
        }

        // 5. Long-poll for manual tasks / config updates or send scheduled heartbeat.
        let now_after_flush = Instant::now();
        let heartbeat_due = now_after_flush >= sched.next_heartbeat;
        let can_long_poll = !flushed_ok
            && backoff_secs == 0
            && !auth_rejected
            && (!pending_flush || spool.is_empty());
        let mut wake_for_work = sched
            .next_metrics
            .min(sched.next_traffic)
            .min(sched.next_disk)
            .min(sched.next_heartbeat);
        if !auto_probes_disabled {
            if !tracker.running_net {
                wake_for_work = wake_for_work.min(sched.next_net);
            }
            if !tracker.running_ip {
                wake_for_work = wake_for_work.min(sched.next_ip);
            }
            if !tracker.running_svc {
                wake_for_work = wake_for_work.min(sched.next_svc);
            }
        }
        let until_work = wake_for_work.saturating_duration_since(now_after_flush);
        let skip_for_imminent_work = !heartbeat_due && until_work <= Duration::from_secs(2);

        if can_long_poll && (heartbeat_due || (now_after_flush >= next_poll && !skip_for_imminent_work)) {
            let max_wait = test_poll_override.unwrap_or(POLL_LONG_SECS);
            let wait_secs = if heartbeat_due {
                0
            } else {
                until_work.as_secs().min(max_wait)
            };
            let poll_started = Instant::now();
            let outcome = tokio::select! {
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                    continue;
                }
                Some(ev) = ev_rx.recv() => {
                    tracker.handle_event(ev, &mut spool, &boot_id);
                    pending_flush = true;
                    continue;
                }
                r = poll_tasks(&client, &cfg, runtime_cfg.config_version, heartbeat_due, wait_secs) => r,
            };
            match outcome {
                PollOutcome::Ok(resp) => {
                    backoff_secs = 0;
                    auth_rejected = false;
                    let after = Instant::now();
                    let elapsed = after.saturating_duration_since(poll_started);
                    let had_config = resp.config.is_some();
                    if let Some(new_cfg) = resp.config {
                        let changed = new_cfg.config_version != runtime_cfg.config_version;
                        runtime_cfg = new_cfg;
                        if changed {
                            sched.recompute_for_config(&runtime_cfg, after);
                        }
                    }
                    if heartbeat_due {
                        sched.last_heartbeat = Some(after);
                        sched.next_heartbeat = after
                            + Duration::from_secs(
                                runtime_cfg.intervals.heartbeat_interval_secs.max(1),
                            );
                    }
                    let had_directives =
                        !resp.pending_tasks.is_empty() || !resp.cancelled_task_ids.is_empty() || had_config;
                    tracker.apply_cancellations(resp.cancelled_task_ids);
                    dispatch_pending_batch(
                        resp.pending_tasks,
                        resp.server_time,
                        &runtime_cfg,
                        &mut cpu_sampler,
                        &mut spool,
                        &mut tracker,
                        &shutdown_rx,
                        &ev_tx,
                        &boot_id,
                        &mut pending_flush,
                    )
                    .await;
                    if pending_flush && !spool.is_empty() {
                        // Immediately upload synchronous task results (e.g. CollectMetrics) or speedtest running state.
                        next_poll = after;
                        continue;
                    }
                    let fallback_iv = if tracker.active_speedtest.is_some() {
                        POLL_SPEEDTEST_SECS
                    } else if tracker.any_running() {
                        test_poll_override.unwrap_or(POLL_TASK_SECS)
                    } else {
                        test_poll_override.unwrap_or_else(|| {
                            runtime_cfg
                                .intervals
                                .heartbeat_interval_secs
                                .min(POLL_IDLE_MAX_SECS)
                        })
                    };
                    // Guard against tight loops when talking to an older Hub or mock that ignores ?wait=.
                    let server_short_polled = wait_secs >= 2
                        && !had_directives
                        && elapsed < Duration::from_secs(wait_secs.saturating_sub(2).max(1));
                    if wait_secs >= 2 && !had_directives {
                        short_poll_fallback = server_short_polled;
                    }
                    next_poll = if server_short_polled {
                        after + Duration::from_secs(fallback_iv)
                    } else {
                        after + Duration::from_millis(100)
                    };
                }
                PollOutcome::Unauthorized => {
                    auth_rejected = true;
                    backoff_secs = 60;
                    warn!("task poll rejected (401); credential may be revoked");
                    next_poll = Instant::now() + Duration::from_secs(backoff_secs);
                }
                PollOutcome::Transient(msg) => {
                    backoff_secs = if backoff_secs == 0 {
                        initial_backoff
                    } else {
                        (backoff_secs * 2).min(MAX_BACKOFF_SECS)
                    };
                    warn!(backoff_secs, error = %msg, "task poll failed; backing off");
                    next_poll = Instant::now() + Duration::from_secs(backoff_secs);
                }
            }
        }

        let mut wake = sched
            .next_metrics
            .min(sched.next_traffic)
            .min(sched.next_disk)
            .min(next_poll);
        if backoff_secs == 0 {
            wake = wake.min(sched.next_heartbeat);
        }
        if !auto_probes_disabled {
            if !tracker.running_net {
                wake = wake.min(sched.next_net);
            }
            if !tracker.running_ip {
                wake = wake.min(sched.next_ip);
            }
            if !tracker.running_svc {
                wake = wake.min(sched.next_svc);
            }
        }
        let sleep_dur = wake
            .saturating_duration_since(Instant::now())
            .min(Duration::from_secs(15))
            .max(Duration::from_millis(100));

        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            Some(ev) = ev_rx.recv() => {
                tracker.handle_event(ev, &mut spool, &boot_id);
                pending_flush = true;
            }
            _ = tokio::time::sleep(sleep_dur) => {}
        }
    }

    if let Some((_, tx)) = tracker.active_speedtest.take() {
        let _ = tx.send(true);
    }
    if !spool.is_empty() {
        let mut ignored_p = Vec::new();
        let mut ignored_c = Vec::new();
        let mut st = unix_now_secs();
        let _ = flush_spool(
            &client,
            &cfg,
            &mut spool,
            &mut runtime_cfg,
            &mut sched,
            &mut ignored_p,
            &mut ignored_c,
            &mut st,
        )
        .await;
        if let Err(e) = spool.persist_if_dirty() {
            warn!(error = %e, "could not persist spool on shutdown");
        }
    }
    info!("personal-hub-agent stopped cleanly");
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn dispatch_pending_batch(
    tasks: Vec<PendingTask>,
    server_time: i64,
    runtime_cfg: &AgentConfig,
    cpu_sampler: &mut CpuSampler,
    spool: &mut ReportSpool,
    tracker: &mut TaskStateTracker,
    shutdown_rx: &watch::Receiver<bool>,
    ev_tx: &mpsc::Sender<CollectorEvent>,
    boot_id: &str,
    pending_flush: &mut bool,
) {
    tracker
        .completed_task_ids
        .retain(|_, seen| seen.elapsed() < Duration::from_secs(1800));
    for task in tasks {
        if tracker.completed_task_ids.contains_key(&task.task_id)
            || tracker.cancelled_task_ids.contains_key(&task.task_id)
        {
            continue;
        }
        tracker
            .completed_task_ids
            .insert(task.task_id.clone(), Instant::now());
        if matches!(task.task, TaskType::Speedtest { .. })
            && server_time.saturating_sub(task.created_at) > SPEEDTEST_MAX_QUEUE_AGE_SECS
        {
            let mut item = empty_item(boot_id, unix_now_secs());
            item.task_update = Some(TaskUpdate {
                task_id: task.task_id,
                state: TaskState::Failed,
                message: Some("测速任务已过期，拒绝迟到执行以避免额外流量消耗".to_owned()),
            });
            spool.push(item);
            *pending_flush = true;
            continue;
        }
        dispatch_task(
            task,
            runtime_cfg,
            cpu_sampler,
            spool,
            tracker,
            shutdown_rx,
            ev_tx,
            boot_id,
        )
        .await;
        *pending_flush = true;
    }
}

#[allow(clippy::too_many_arguments)]
async fn dispatch_task(
    pending: PendingTask,
    runtime_cfg: &AgentConfig,
    cpu_sampler: &mut CpuSampler,
    spool: &mut ReportSpool,
    tracker: &mut TaskStateTracker,
    shutdown_rx: &watch::Receiver<bool>,
    ev_tx: &mpsc::Sender<CollectorEvent>,
    boot_id: &str,
) {
    let task_id = pending.task_id;
    match pending.task {
        TaskType::CollectMetrics => {
            let metrics = collect_resource_metrics(
                cpu_sampler,
                runtime_cfg.nic_filter.as_deref(),
                true,
                true,
            )
            .await;
            let mut item = empty_item(boot_id, unix_now_secs());
            item.metrics = Some(metrics);
            item.task_update = Some(TaskUpdate {
                task_id,
                state: TaskState::Completed,
                message: None,
            });
            spool.push(item);
        }
        TaskType::NetQuality => {
            if tracker.running_net {
                let _ = ev_tx
                    .send(CollectorEvent::TaskFailed {
                        task_id,
                        kind: "noop",
                        message: "已有三网检测正在执行".to_owned(),
                    })
                    .await;
                return;
            }
            tracker.running_net = true;
            let targets = runtime_cfg.enabled_net_targets.clone();
            let packets = runtime_cfg.intervals.net_quality_packets;
            let cancel = shutdown_rx.clone();
            let tx = ev_tx.clone();
            tokio::spawn(async move {
                let round = run_net_quality_round(&targets, packets, cancel).await;
                let _ = tx
                    .send(CollectorEvent::NetQuality {
                        task_id: Some(task_id),
                        round,
                    })
                    .await;
            });
        }
        TaskType::PublicIp => {
            if tracker.running_ip {
                let _ = ev_tx
                    .send(CollectorEvent::TaskFailed {
                        task_id,
                        kind: "noop",
                        message: "已有公网 IP 检测正在执行".to_owned(),
                    })
                    .await;
                return;
            }
            tracker.running_ip = true;
            let tx = ev_tx.clone();
            tokio::spawn(async move {
                let obs = detect_public_ips().await;
                let _ = tx
                    .send(CollectorEvent::PublicIp {
                        task_id: Some(task_id),
                        obs,
                    })
                    .await;
            });
        }
        TaskType::ServiceCheck {
            service_id,
            ip_version,
        } => {
            if tracker.running_svc {
                let _ = ev_tx
                    .send(CollectorEvent::TaskFailed {
                        task_id,
                        kind: "noop",
                        message: "已有服务可用性检测正在执行".to_owned(),
                    })
                    .await;
                return;
            }
            tracker.running_svc = true;
            let services = runtime_cfg.enabled_services.clone();
            let cancel = shutdown_rx.clone();
            let tx = ev_tx.clone();
            tokio::spawn(async move {
                let checks =
                    run_service_checks(&services, service_id.as_deref(), ip_version, cancel).await;
                let _ = tx
                    .send(CollectorEvent::Services {
                        task_id: Some(task_id),
                        checks,
                    })
                    .await;
            });
        }
        TaskType::Speedtest { preset } => {
            if tracker.active_speedtest.is_some() {
                let _ = ev_tx
                    .send(CollectorEvent::TaskFailed {
                        task_id,
                        kind: "noop",
                        message: "已有测速任务正在执行".to_owned(),
                    })
                    .await;
                return;
            }
            let (cancel_tx, cancel_rx) = watch::channel(false);
            let cancel_tx_fwd = cancel_tx.clone();
            tracker.active_speedtest = Some((task_id.clone(), cancel_tx));
            // Immediately record running state so the server tracks execution start accurately.
            let mut running_item = empty_item(boot_id, unix_now_secs());
            running_item.task_update = Some(TaskUpdate {
                task_id: task_id.clone(),
                state: TaskState::Running,
                message: None,
            });
            spool.push(running_item);

            let tx = ev_tx.clone();
            let tid = task_id.clone();
            let mut shut = shutdown_rx.clone();
            tokio::spawn(async move {
                let speed_task = run_manual_speedtest(tid.clone(), preset, cancel_rx);
                tokio::pin!(speed_task);
                let result = tokio::select! {
                    r = &mut speed_task => r,
                    _ = shut.changed() => {
                        let _ = cancel_tx_fwd.send(true);
                        speed_task.await
                    }
                };
                let _ = tx
                    .send(CollectorEvent::Speedtest {
                        task_id: tid,
                        result,
                    })
                    .await;
            });
        }
    }
}

enum FlushOutcome {
    Ok,
    Unauthorized,
    Transient(String),
}

fn validate_report_ack(ack: &ReportAck, expected_items: usize) -> Result<(), String> {
    let total = ack
        .accepted
        .checked_add(ack.deduplicated)
        .ok_or_else(|| "report ack counter overflow".to_owned())?;
    if total != expected_items {
        return Err(format!(
            "report ack count mismatch: expected {expected_items}, got accepted={} deduplicated={}",
            ack.accepted, ack.deduplicated
        ));
    }
    if ack.config_version < 1 || ack.server_time <= 0 {
        return Err(format!(
            "report ack invalid metadata: config_version={} server_time={}",
            ack.config_version, ack.server_time
        ));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn flush_spool(
    client: &reqwest::Client,
    cfg: &AgentFileConfig,
    spool: &mut ReportSpool,
    runtime_cfg: &mut AgentConfig,
    sched: &mut Schedule,
    out_pending: &mut Vec<PendingTask>,
    out_cancelled: &mut Vec<String>,
    out_server_time: &mut i64,
) -> FlushOutcome {
    while !spool.is_empty() {
        let url = format!(
            "{}?config_version={}",
            make_url(&cfg.server_url, "/probe/agent/report"),
            runtime_cfg.config_version
        );
        let items = spool.take_batch(MAX_REPORT_BATCH_ITEMS.min(16));
        let expected_items = items.len();
        let batch = ReportBatch {
            server_id: cfg.server_id.clone(),
            agent_version: AGENT_VERSION.to_owned(),
            items: items.clone(),
        };
        let resp = match client
            .post(&url)
            .timeout(REPORT_TIMEOUT)
            .bearer_auth(&cfg.device_token)
            .json(&batch)
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                spool.push_front_batch(items);
                return FlushOutcome::Transient(e.to_string());
            }
        };
        let status = resp.status();
        if status == reqwest::StatusCode::UNAUTHORIZED {
            spool.push_front_batch(items);
            return FlushOutcome::Unauthorized;
        }
        if !status.is_success() {
            spool.push_front_batch(items);
            return FlushOutcome::Transient(format!("HTTP {}", status.as_u16()));
        }
        let (body, truncated) = match read_bounded_body(resp, MAX_REPORT_BODY_BYTES).await {
            Ok(v) => v,
            Err(e) => {
                spool.push_front_batch(items);
                return FlushOutcome::Transient(format!("invalid report ack body: {e}"));
            }
        };
        if truncated {
            spool.push_front_batch(items);
            return FlushOutcome::Transient("report ack body exceeded limit".to_owned());
        }
        let ack = match serde_json::from_slice::<ReportAck>(&body) {
            Ok(a) => a,
            Err(e) => {
                spool.push_front_batch(items);
                return FlushOutcome::Transient(format!("invalid report ack json: {e}"));
            }
        };
        if let Err(err) = validate_report_ack(&ack, expected_items) {
            spool.push_front_batch(items);
            return FlushOutcome::Transient(err);
        }
        *out_server_time = ack.server_time;
        if let Some(new_cfg) = ack.config {
            let changed = new_cfg.config_version != runtime_cfg.config_version;
            *runtime_cfg = new_cfg;
            if changed {
                sched.recompute_for_config(runtime_cfg, Instant::now());
            }
        }
        out_pending.extend(ack.pending_tasks);
        out_cancelled.extend(ack.cancelled_task_ids);
    }
    FlushOutcome::Ok
}

enum PollOutcome {
    Ok(Box<TasksPollResponse>),
    Unauthorized,
    Transient(String),
}

async fn poll_tasks(
    client: &reqwest::Client,
    cfg: &AgentFileConfig,
    config_version: i64,
    heartbeat: bool,
    wait_secs: u64,
) -> PollOutcome {
    let mut url = format!(
        "{}?config_version={config_version}",
        make_url(&cfg.server_url, "/probe/agent/tasks")
    );
    if heartbeat {
        url.push_str("&heartbeat=1");
    }
    if wait_secs > 0 {
        url.push_str(&format!("&wait={wait_secs}"));
    }
    let req_timeout = Duration::from_secs(wait_secs.saturating_add(15));
    let resp = match client
        .get(&url)
        .timeout(req_timeout)
        .bearer_auth(&cfg.device_token)
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => return PollOutcome::Transient(e.to_string()),
    };
    let status = resp.status();
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return PollOutcome::Unauthorized;
    }
    if !status.is_success() {
        return PollOutcome::Transient(format!("HTTP {}", status.as_u16()));
    }
    let (body, truncated) = match read_bounded_body(resp, MAX_REPORT_BODY_BYTES).await {
        Ok(v) => v,
        Err(e) => return PollOutcome::Transient(format!("invalid poll body: {e}")),
    };
    if truncated {
        return PollOutcome::Transient("poll payload exceeded limit".to_owned());
    }
    match serde_json::from_slice::<TasksPollResponse>(&body) {
        Ok(data) if data.config_version >= 1 && data.server_time > 0 => {
            PollOutcome::Ok(Box::new(data))
        }
        Ok(_) => PollOutcome::Transient("invalid poll metadata".to_owned()),
        Err(e) => PollOutcome::Transient(format!("invalid poll payload: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedule_recomputes_deadlines_immediately_when_intervals_change() {
        let t0 = Instant::now();
        let mut sched = Schedule::new(t0, "edge-1", false);
        sched.last_metrics = Some(t0);
        sched.last_traffic = Some(t0);
        sched.last_heartbeat = Some(t0);
        sched.last_disk = Some(t0);
        sched.next_metrics = t0 + Duration::from_secs(300);
        sched.next_traffic = t0 + Duration::from_secs(300);
        sched.next_heartbeat = t0 + Duration::from_secs(300);
        sched.next_disk = t0 + Duration::from_secs(300);

        let mut cfg = AgentConfig::default();
        cfg.intervals.resource_interval_secs = 300;
        cfg.intervals.traffic_interval_secs = 30;
        cfg.intervals.heartbeat_interval_secs = 45;
        cfg.intervals.disk_interval_secs = 60;

        let now = t0 + Duration::from_secs(35);
        sched.recompute_for_config(&cfg, now);
        assert_eq!(sched.next_metrics, t0 + Duration::from_secs(300));
        assert_eq!(sched.next_traffic, now);
        assert_eq!(sched.next_heartbeat, t0 + Duration::from_secs(45));
        assert_eq!(sched.next_disk, t0 + Duration::from_secs(60));
        assert!(sched.next_disk < sched.next_metrics);
    }

    #[test]
    fn validate_report_ack_rejects_empty_zero_mismatch_and_bad_metadata() {
        assert!(serde_json::from_slice::<ReportAck>(b"{}").is_err());

        let base = ReportAck {
            accepted: 0,
            deduplicated: 0,
            config_version: 1,
            server_time: 1_766_102_400,
            config: None,
            pending_tasks: Vec::new(),
            cancelled_task_ids: Vec::new(),
        };
        assert!(validate_report_ack(&base, 2).is_err());

        let partial = ReportAck {
            accepted: 1,
            deduplicated: 0,
            ..base.clone()
        };
        assert!(validate_report_ack(&partial, 2).is_err());

        let overflow = ReportAck {
            accepted: 2,
            deduplicated: 1,
            ..base.clone()
        };
        assert!(validate_report_ack(&overflow, 2).is_err());

        let bad_ver = ReportAck {
            accepted: 2,
            config_version: 0,
            ..base.clone()
        };
        assert!(validate_report_ack(&bad_ver, 2).is_err());

        let bad_ts = ReportAck {
            accepted: 2,
            server_time: 0,
            ..base.clone()
        };
        assert!(validate_report_ack(&bad_ts, 2).is_err());

        let valid_dedup = ReportAck {
            accepted: 1,
            deduplicated: 1,
            ..base
        };
        assert!(validate_report_ack(&valid_dedup, 2).is_ok());
    }
}
