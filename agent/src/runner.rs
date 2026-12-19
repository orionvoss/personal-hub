//! Main low-resource agent scheduling loop with stagger, single-flight guards, offline spool, and backoff.

use crate::{config::AgentFileConfig, spool::ReportSpool};
use probe_core::{
    AGENT_VERSION, AgentConfig, MAX_REPORT_BATCH_ITEMS, PendingTask, ReportAck, ReportBatch,
    ReportItem, TaskState, TaskType, TaskUpdate, TasksPollResponse,
    net_quality::run_net_quality_round,
    public_ip::detect_public_ips,
    random_hex,
    services::run_service_checks,
    speedtest::run_manual_speedtest,
    stagger_offset_secs,
    sysinfo::{CpuSampler, collect_resource_metrics, collect_static_info, read_boot_id},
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
const POLL_IDLE_SECS: u64 = 15;
const POLL_SPEEDTEST_SECS: u64 = 3;
const MAX_BACKOFF_SECS: u64 = 120;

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

fn build_http_client() -> Result<reqwest::Client, String> {
    let mut cb = reqwest::Client::builder()
        .timeout(REPORT_TIMEOUT)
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

pub async fn run_agent(
    cfg: AgentFileConfig,
    spool_path: PathBuf,
    mut shutdown_rx: watch::Receiver<bool>,
) -> Result<(), String> {
    let client = build_http_client()?;
    let mut spool = ReportSpool::load(spool_path);
    let mut runtime_cfg = AgentConfig::default();
    if let Ok(raw) = std::env::var("PERSONAL_HUB_AGENT_POLL_SECS")
        && let Ok(v) = raw.parse::<u64>()
    {
        let _ = v; // Keep bounded poll override in loop below.
    }
    let test_poll_override = if crate::config::allow_insecure_loopback() {
        std::env::var("PERSONAL_HUB_AGENT_POLL_SECS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|v| *v >= 1 && *v <= 60)
    } else {
        None
    };

    let boot_id = read_boot_id();
    let static_info = collect_static_info();
    let mut cpu_sampler = CpuSampler::new();

    // Deterministic stagger so multiple agents never burst together.
    let net_stagger = stagger_offset_secs(&cfg.server_id, "net", 300).min(60);
    let svc_stagger = stagger_offset_secs(&cfg.server_id, "svc", 1800).min(120);
    let disk_stagger = stagger_offset_secs(&cfg.server_id, "disk", 300).min(60);

    let now = Instant::now();
    // Collect initial resource + disk + static info immediately on startup.
    let mut next_metrics = now;
    let mut next_disk = now + Duration::from_secs(disk_stagger.min(5));
    let mut next_net_quality = now
        + Duration::from_secs(if crate::config::allow_insecure_loopback() {
            2
        } else {
            30 + net_stagger
        });
    let mut next_public_ip = now + Duration::from_secs(5);
    let mut next_services = now + Duration::from_secs(60 + svc_stagger);
    let mut next_poll = now + Duration::from_secs(2);
    let mut backoff_secs = 0u64;
    let mut auth_rejected = false;
    let mut sent_static_info = false;
    let mut pending_flush = false;

    let mut running_net = false;
    let mut running_ip = false;
    let mut running_svc = false;
    let mut active_speedtest: Option<(String, watch::Sender<bool>)> = None;
    let mut completed_task_ids: HashMap<String, Instant> = HashMap::new();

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
            match ev {
                CollectorEvent::NetQuality { task_id, round } => {
                    running_net = false;
                    spool.push(ReportItem {
                        report_id: new_report_id(),
                        ts: round.ts,
                        boot_id: boot_id.clone(),
                        static_info: None,
                        metrics: None,
                        net_quality_round: Some(round),
                        public_ips: None,
                        service_checks: None,
                        speedtest_result: None,
                        task_update: task_id.map(|id| TaskUpdate {
                            task_id: id,
                            state: TaskState::Completed,
                            message: None,
                        }),
                    });
                    pending_flush = true;
                }
                CollectorEvent::PublicIp { task_id, obs } => {
                    running_ip = false;
                    spool.push(ReportItem {
                        report_id: new_report_id(),
                        ts: unix_now_secs(),
                        boot_id: boot_id.clone(),
                        static_info: None,
                        metrics: None,
                        net_quality_round: None,
                        public_ips: Some(obs),
                        service_checks: None,
                        speedtest_result: None,
                        task_update: task_id.map(|id| TaskUpdate {
                            task_id: id,
                            state: TaskState::Completed,
                            message: None,
                        }),
                    });
                    pending_flush = true;
                }
                CollectorEvent::Services { task_id, checks } => {
                    running_svc = false;
                    spool.push(ReportItem {
                        report_id: new_report_id(),
                        ts: unix_now_secs(),
                        boot_id: boot_id.clone(),
                        static_info: None,
                        metrics: None,
                        net_quality_round: None,
                        public_ips: None,
                        service_checks: Some(checks),
                        speedtest_result: None,
                        task_update: task_id.map(|id| TaskUpdate {
                            task_id: id,
                            state: TaskState::Completed,
                            message: None,
                        }),
                    });
                    pending_flush = true;
                }
                CollectorEvent::Speedtest { task_id, result } => {
                    active_speedtest = None;
                    let state = match result.status.as_str() {
                        "cancelled" => TaskState::Cancelled,
                        "failed" => TaskState::Failed,
                        _ => TaskState::Completed,
                    };
                    let msg = result.error.clone();
                    spool.push(ReportItem {
                        report_id: new_report_id(),
                        ts: unix_now_secs(),
                        boot_id: boot_id.clone(),
                        static_info: None,
                        metrics: None,
                        net_quality_round: None,
                        public_ips: None,
                        service_checks: None,
                        speedtest_result: Some(result),
                        task_update: Some(TaskUpdate {
                            task_id,
                            state,
                            message: msg,
                        }),
                    });
                    pending_flush = true;
                }
                CollectorEvent::TaskFailed {
                    task_id,
                    kind,
                    message,
                } => {
                    match kind {
                        "net" => running_net = false,
                        "ip" => running_ip = false,
                        "svc" => running_svc = false,
                        _ => {}
                    }
                    spool.push(ReportItem {
                        report_id: new_report_id(),
                        ts: unix_now_secs(),
                        boot_id: boot_id.clone(),
                        static_info: None,
                        metrics: None,
                        net_quality_round: None,
                        public_ips: None,
                        service_checks: None,
                        speedtest_result: None,
                        task_update: Some(TaskUpdate {
                            task_id,
                            state: TaskState::Failed,
                            message: Some(message),
                        }),
                    });
                    pending_flush = true;
                }
            }
        }

        let now = Instant::now();

        // 2. Resource & disk collection.
        if now >= next_metrics {
            let include_disks = now >= next_disk || !sent_static_info;
            let metrics = collect_resource_metrics(
                &mut cpu_sampler,
                runtime_cfg.nic_filter.as_deref(),
                include_disks,
            )
            .await;
            let si = if !sent_static_info {
                Some(static_info.clone())
            } else {
                None
            };
            spool.push(ReportItem {
                report_id: new_report_id(),
                ts: unix_now_secs(),
                boot_id: boot_id.clone(),
                static_info: si,
                metrics: Some(metrics),
                net_quality_round: None,
                public_ips: None,
                service_checks: None,
                speedtest_result: None,
                task_update: None,
            });
            sent_static_info = true;
            pending_flush = true;
            let res_iv = runtime_cfg.intervals.resource_interval_secs.max(1);
            next_metrics = Instant::now() + Duration::from_secs(res_iv);
            if include_disks {
                let disk_iv = runtime_cfg.intervals.disk_interval_secs.max(60);
                next_disk = Instant::now() + Duration::from_secs(disk_iv);
            }
        }

        // 3. Scheduled background collectors (skip auto probes in test when disabled).
        let auto_probes_disabled =
            std::env::var_os("PERSONAL_HUB_PROBE_DISABLE_AUTO").is_some_and(|v| v == "1");
        if !auto_probes_disabled {
            if now >= next_net_quality && !running_net {
                running_net = true;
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
                next_net_quality =
                    now + Duration::from_secs(runtime_cfg.intervals.net_quality_interval_secs);
            }

            if now >= next_public_ip && !running_ip {
                running_ip = true;
                let tx = ev_tx.clone();
                tokio::spawn(async move {
                    let obs = detect_public_ips().await;
                    let _ = tx
                        .send(CollectorEvent::PublicIp { task_id: None, obs })
                        .await;
                });
                next_public_ip =
                    now + Duration::from_secs(runtime_cfg.intervals.public_ip_interval_secs);
            }

            if now >= next_services && !running_svc {
                running_svc = true;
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
                next_services =
                    now + Duration::from_secs(runtime_cfg.intervals.services_interval_secs);
            }
        }

        // 4. Flush pending reports when due and not in auth rejection backoff.
        if pending_flush
            && !spool.is_empty()
            && now + Duration::from_secs(1) >= next_poll
            && (backoff_secs == 0 || !auth_rejected)
        {
            match flush_spool(&client, &cfg, &mut spool, &mut runtime_cfg).await {
                FlushOutcome::Ok => {
                    pending_flush = !spool.is_empty();
                    backoff_secs = 0;
                    auth_rejected = false;
                    // Persist removal if an earlier spool file existed.
                    let _ = spool.persist_if_dirty();
                }
                FlushOutcome::Unauthorized => {
                    auth_rejected = true;
                    backoff_secs = 60;
                    warn!("server rejected agent credential (401); backing off 60s");
                    let _ = spool.persist_if_dirty();
                    next_poll = Instant::now() + Duration::from_secs(backoff_secs);
                }
                FlushOutcome::Transient(msg) => {
                    backoff_secs = if backoff_secs == 0 {
                        10
                    } else {
                        (backoff_secs * 2).min(MAX_BACKOFF_SECS)
                    };
                    warn!(backoff_secs, error = %msg, "report upload failed; retaining in bounded spool");
                    let _ = spool.persist_if_dirty();
                    next_poll = Instant::now() + Duration::from_secs(backoff_secs);
                }
            }
        }

        // 5. Lightweight task polling.
        if now >= next_poll {
            let poll_interval = if active_speedtest.is_some() {
                POLL_SPEEDTEST_SECS
            } else {
                test_poll_override.unwrap_or(POLL_IDLE_SECS)
            };
            match poll_tasks(&client, &cfg, runtime_cfg.config_version).await {
                PollOutcome::Ok(resp) => {
                    backoff_secs = 0;
                    auth_rejected = false;
                    if let Some(new_cfg) = resp.config {
                        runtime_cfg = new_cfg;
                    }
                    for cid in resp.cancelled_task_ids {
                        if let Some((active_id, tx)) = &active_speedtest
                            && active_id == &cid
                        {
                            let _ = tx.send(true);
                        }
                    }
                    completed_task_ids.retain(|_, seen| seen.elapsed() < Duration::from_secs(600));
                    for task in resp.pending_tasks {
                        if completed_task_ids.contains_key(&task.task_id) {
                            continue;
                        }
                        completed_task_ids.insert(task.task_id.clone(), Instant::now());
                        dispatch_task(
                            task,
                            &runtime_cfg,
                            &mut cpu_sampler,
                            &mut spool,
                            &mut running_net,
                            &mut running_ip,
                            &mut running_svc,
                            &mut active_speedtest,
                            &shutdown_rx,
                            &ev_tx,
                            &boot_id,
                        )
                        .await;
                        pending_flush = true;
                    }
                    next_poll = Instant::now() + Duration::from_secs(poll_interval);
                }
                PollOutcome::Unauthorized => {
                    auth_rejected = true;
                    backoff_secs = 60;
                    warn!("task poll rejected (401); credential may be revoked");
                    next_poll = Instant::now() + Duration::from_secs(backoff_secs);
                }
                PollOutcome::Transient(msg) => {
                    backoff_secs = if backoff_secs == 0 {
                        10
                    } else {
                        (backoff_secs * 2).min(MAX_BACKOFF_SECS)
                    };
                    warn!(backoff_secs, error = %msg, "task poll failed; backing off");
                    next_poll = Instant::now() + Duration::from_secs(backoff_secs);
                }
            }
        }

        // Wait cleanly until the next scheduled deadline, event, or shutdown.
        let mut wake = next_metrics.min(next_poll);
        if !auto_probes_disabled {
            wake = wake
                .min(next_net_quality)
                .min(next_public_ip)
                .min(next_services);
        }
        let sleep_dur = wake
            .saturating_duration_since(Instant::now())
            .min(Duration::from_secs(10))
            .max(Duration::from_millis(100));

        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            Some(ev) = ev_rx.recv() => {
                // Re-process on top of loop via temporary handling.
                match ev {
                    CollectorEvent::NetQuality { task_id, round } => {
                        running_net = false;
                        spool.push(ReportItem {
                            report_id: new_report_id(),
                            ts: round.ts,
                            boot_id: boot_id.clone(),
                            static_info: None,
                            metrics: None,
                            net_quality_round: Some(round),
                            public_ips: None,
                            service_checks: None,
                            speedtest_result: None,
                            task_update: task_id.map(|id| TaskUpdate { task_id: id, state: TaskState::Completed, message: None }),
                        });
                        pending_flush = true;
                    }
                    CollectorEvent::PublicIp { task_id, obs } => {
                        running_ip = false;
                        spool.push(ReportItem {
                            report_id: new_report_id(),
                            ts: unix_now_secs(),
                            boot_id: boot_id.clone(),
                            static_info: None,
                            metrics: None,
                            net_quality_round: None,
                            public_ips: Some(obs),
                            service_checks: None,
                            speedtest_result: None,
                            task_update: task_id.map(|id| TaskUpdate { task_id: id, state: TaskState::Completed, message: None }),
                        });
                        pending_flush = true;
                    }
                    CollectorEvent::Services { task_id, checks } => {
                        running_svc = false;
                        spool.push(ReportItem {
                            report_id: new_report_id(),
                            ts: unix_now_secs(),
                            boot_id: boot_id.clone(),
                            static_info: None,
                            metrics: None,
                            net_quality_round: None,
                            public_ips: None,
                            service_checks: Some(checks),
                            speedtest_result: None,
                            task_update: task_id.map(|id| TaskUpdate { task_id: id, state: TaskState::Completed, message: None }),
                        });
                        pending_flush = true;
                    }
                    CollectorEvent::Speedtest { task_id, result } => {
                        active_speedtest = None;
                        let state = match result.status.as_str() {
                            "cancelled" => TaskState::Cancelled,
                            "failed" => TaskState::Failed,
                            _ => TaskState::Completed,
                        };
                        let msg = result.error.clone();
                        spool.push(ReportItem {
                            report_id: new_report_id(),
                            ts: unix_now_secs(),
                            boot_id: boot_id.clone(),
                            static_info: None,
                            metrics: None,
                            net_quality_round: None,
                            public_ips: None,
                            service_checks: None,
                            speedtest_result: Some(result),
                            task_update: Some(TaskUpdate { task_id, state, message: msg }),
                        });
                        pending_flush = true;
                    }
                    CollectorEvent::TaskFailed { task_id, kind, message } => {
                        match kind {
                            "net" => running_net = false,
                            "ip" => running_ip = false,
                            "svc" => running_svc = false,
                            _ => {}
                        }
                        spool.push(ReportItem {
                            report_id: new_report_id(),
                            ts: unix_now_secs(),
                            boot_id: boot_id.clone(),
                            static_info: None,
                            metrics: None,
                            net_quality_round: None,
                            public_ips: None,
                            service_checks: None,
                            speedtest_result: None,
                            task_update: Some(TaskUpdate { task_id, state: TaskState::Failed, message: Some(message) }),
                        });
                        pending_flush = true;
                    }
                }
            }
            _ = tokio::time::sleep(sleep_dur) => {}
        }
    }

    if let Some((_, tx)) = active_speedtest.take() {
        let _ = tx.send(true);
    }
    if !spool.is_empty() {
        // Attempt one final short flush; otherwise persist to spool for next restart.
        let _ = flush_spool(&client, &cfg, &mut spool, &mut runtime_cfg).await;
        if let Err(e) = spool.persist_if_dirty() {
            warn!(error = %e, "could not persist spool on shutdown");
        }
    }
    info!("personal-hub-agent stopped cleanly");
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn dispatch_task(
    pending: PendingTask,
    runtime_cfg: &AgentConfig,
    cpu_sampler: &mut CpuSampler,
    spool: &mut ReportSpool,
    running_net: &mut bool,
    running_ip: &mut bool,
    running_svc: &mut bool,
    active_speedtest: &mut Option<(String, watch::Sender<bool>)>,
    shutdown_rx: &watch::Receiver<bool>,
    ev_tx: &mpsc::Sender<CollectorEvent>,
    boot_id: &str,
) {
    let task_id = pending.task_id;
    match pending.task {
        TaskType::CollectMetrics => {
            let metrics =
                collect_resource_metrics(cpu_sampler, runtime_cfg.nic_filter.as_deref(), true)
                    .await;
            spool.push(ReportItem {
                report_id: new_report_id(),
                ts: unix_now_secs(),
                boot_id: boot_id.to_owned(),
                static_info: None,
                metrics: Some(metrics),
                net_quality_round: None,
                public_ips: None,
                service_checks: None,
                speedtest_result: None,
                task_update: Some(TaskUpdate {
                    task_id,
                    state: TaskState::Completed,
                    message: None,
                }),
            });
        }
        TaskType::NetQuality => {
            if *running_net {
                let _ = ev_tx
                    .send(CollectorEvent::TaskFailed {
                        task_id,
                        kind: "noop",
                        message: "已有三网检测正在执行".to_owned(),
                    })
                    .await;
                return;
            }
            *running_net = true;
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
            if *running_ip {
                let _ = ev_tx
                    .send(CollectorEvent::TaskFailed {
                        task_id,
                        kind: "noop",
                        message: "已有公网 IP 检测正在执行".to_owned(),
                    })
                    .await;
                return;
            }
            *running_ip = true;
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
            if *running_svc {
                let _ = ev_tx
                    .send(CollectorEvent::TaskFailed {
                        task_id,
                        kind: "noop",
                        message: "已有服务可用性检测正在执行".to_owned(),
                    })
                    .await;
                return;
            }
            *running_svc = true;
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
            if active_speedtest.is_some() {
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
            *active_speedtest = Some((task_id.clone(), cancel_tx));
            let tx = ev_tx.clone();
            let tid = task_id.clone();
            let mut shut = shutdown_rx.clone();
            let cancel_tx_fwd = active_speedtest.as_ref().map(|(_, c)| c.clone());
            tokio::spawn(async move {
                let speed_task = run_manual_speedtest(tid.clone(), preset, cancel_rx);
                tokio::pin!(speed_task);
                let result = tokio::select! {
                    r = &mut speed_task => r,
                    _ = shut.changed() => {
                        if let Some(c) = cancel_tx_fwd {
                            let _ = c.send(true);
                        }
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

async fn flush_spool(
    client: &reqwest::Client,
    cfg: &AgentFileConfig,
    spool: &mut ReportSpool,
    runtime_cfg: &mut AgentConfig,
) -> FlushOutcome {
    let url = make_url(&cfg.server_url, "/probe/agent/report");
    while !spool.is_empty() {
        let items = spool.take_batch(MAX_REPORT_BATCH_ITEMS.min(16));
        let batch = ReportBatch {
            server_id: cfg.server_id.clone(),
            agent_version: AGENT_VERSION.to_owned(),
            items: items.clone(),
        };
        let resp = match client
            .post(&url)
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
        if let Ok(ack) = resp.json::<ReportAck>().await
            && let Some(new_cfg) = ack.config
        {
            *runtime_cfg = new_cfg;
        }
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
) -> PollOutcome {
    let url = format!(
        "{}?config_version={config_version}",
        make_url(&cfg.server_url, "/probe/agent/tasks")
    );
    let resp = match client.get(&url).bearer_auth(&cfg.device_token).send().await {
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
    match resp.json::<TasksPollResponse>().await {
        Ok(data) => PollOutcome::Ok(Box::new(data)),
        Err(e) => PollOutcome::Transient(format!("invalid poll payload: {e}")),
    }
}
