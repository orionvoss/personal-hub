//! Background probe loops: local self-collection, staggered IP refresh, and rollups/retention.

use super::{
    ProbeState,
    state::{empty_report_item, expire_stale_tasks},
};
use crate::modules::probe::{
    ingest::ingest_report_items, ip_quality::IpRefreshScope, storage::rollup_and_prune,
};
use probe_core::{
    AGENT_VERSION, ReportItem,
    net_quality::run_net_quality_round,
    public_ip::detect_public_ips,
    services::run_service_checks,
    sysinfo::{collect_disk_sample, collect_traffic_sample},
    unix_now_secs,
};
use rusqlite::{OptionalExtension, params};
use std::{
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};
use tokio::sync::watch;
use tracing::{info, warn};

fn recompute_deadline(last: Option<Instant>, interval_secs: u64, now: Instant) -> Instant {
    match last {
        Some(prev) => (prev + Duration::from_secs(interval_secs)).max(now),
        None => now,
    }
}

pub(super) async fn local_collector_loop(
    state: Arc<ProbeState>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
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
            if let Err(err) = probe_db
                .call("update local heartbeat", move |conn| {
                    conn.execute(
                        "UPDATE servers SET last_seen_at=?1, updated_at=?1 WHERE id='local-hub'",
                        [ts],
                    )
                })
                .await
            {
                warn!(error = %err, "failed to update local probe heartbeat");
            }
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

pub(super) async fn ingest_local_item(state: &Arc<ProbeState>, item: ReportItem) {
    let Some(probe_db) = state.db_opt() else {
        return;
    };
    let tz = if item.metrics.is_some() || item.traffic_sample.is_some() {
        match state.hub_time_zone().await {
            Ok(zone) => Some(zone),
            Err(err) => {
                warn!(error = %err, "skipping local probe ingest due to hub time zone read failure");
                return;
            }
        }
    } else {
        None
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

pub(super) async fn maintenance_loop(
    state: Arc<ProbeState>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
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
        if let Err(err) = probe_db
            .call("expire stale probe tasks", move |conn| {
                expire_stale_tasks(conn, now_secs)
            })
            .await
        {
            warn!(error = %err, "failed to expire stale probe tasks");
        }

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

pub(super) async fn ip_scheduler_loop(
    state: Arc<ProbeState>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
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
        let candidates = match probe_db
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
        {
            Ok(due) => due,
            Err(err) => {
                warn!(error = %err, "failed to find stale ip quality entries");
                continue;
            }
        };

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
        assert_eq!(recompute_deadline(Some(t0), 30, now), now);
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
        let at_45 = t0 + Duration::from_secs(45);
        assert_eq!(recompute_deadline(Some(t0), 60, at_45), at_60);
    }
}
