//! Transactional report ingestion with deduplication, monotonic traffic accounting,
//! and IP-change snapshot invalidation.

use super::{storage::load_agent_config, traffic::apply_network_sample};
use chrono_tz::Tz;
use probe_core::{AgentConfig, DiskSample, ReportAck, ReportItem, unix_now_secs};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

#[derive(Debug)]
pub(crate) struct IngestOutcome {
    pub(crate) ack: ReportAck,
    pub(crate) changed_ips: Vec<(u8, String)>,
    pub(crate) updated_task_ids: Vec<String>,
    pub(crate) last_task_result: Option<serde_json::Value>,
}

fn to_json_text<T: serde::Serialize>(value: &T) -> rusqlite::Result<String> {
    serde_json::to_string(value).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

fn require_tz(tz: Option<Tz>) -> rusqlite::Result<Tz> {
    tz.ok_or_else(|| {
        rusqlite::Error::ToSqlConversionFailure("missing hub time zone for traffic sample".into())
    })
}

pub(crate) fn ingest_report_items(
    conn: &mut Connection,
    server_id: &str,
    agent_version: &str,
    items: &[ReportItem],
    tz: Option<Tz>,
    client_config_version: Option<i64>,
) -> rusqlite::Result<IngestOutcome> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let outcome = ingest_report_items_in_tx(
        &tx,
        server_id,
        agent_version,
        items,
        tz,
        None,
        client_config_version,
    )?;
    tx.commit()?;
    Ok(outcome)
}

pub(crate) fn ingest_report_items_in_tx(
    tx: &rusqlite::Transaction<'_>,
    server_id: &str,
    agent_version: &str,
    items: &[ReportItem],
    tz: Option<Tz>,
    cached_config: Option<&AgentConfig>,
    client_config_version: Option<i64>,
) -> rusqlite::Result<IngestOutcome> {
    let now = unix_now_secs();
    let mut accepted = 0usize;
    let mut deduplicated = 0usize;
    let mut changed_ips: Vec<(u8, String)> = Vec::new();
    let mut updated_task_ids: Vec<String> = Vec::new();
    let mut last_task_result: Option<serde_json::Value> = None;

    // Sort by timestamp ascending so buffered offline batches apply in chronological order.
    let mut ordered: Vec<&ReportItem> = items.iter().collect();
    ordered.sort_by_key(|i| i.ts);

    let (mut cur_ipv4, mut cur_ipv6): (Option<String>, Option<String>) = tx
        .query_row(
            "SELECT ipv4, ipv6 FROM servers WHERE id=?1",
            [server_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .unwrap_or((None, None));

    if !ordered.is_empty() {
        tx.execute(
            "UPDATE servers SET last_seen_at=?2,agent_version=?3,updated_at=?2 WHERE id=?1",
            params![server_id, now, agent_version],
        )?;
    }
    for item in ordered {
        let ts = item.ts.min(now);
        let mut task_rates = None;
        let mut task_disk: Option<DiskSample> = item.disk_sample.clone();
        let mut item_ip_changed = false;
        let inserted = tx.execute(
            "INSERT OR IGNORE INTO agent_reports_dedup(server_id, report_id, received_at)
             VALUES(?1, ?2, ?3)",
            params![server_id, &item.report_id, now],
        )?;
        if inserted == 0 {
            deduplicated += 1;
            continue;
        }
        accepted += 1;

        if let Some(si) = &item.static_info {
            let si_json = to_json_text(si)?;
            tx.execute(
                "UPDATE servers SET static_info_json=?2, updated_at=?3 WHERE id=?1",
                params![server_id, si_json, now],
            )?;
        }

        if let Some(m) = &item.metrics {
            let rates = if m.nics.is_empty() {
                None
            } else {
                apply_network_sample(tx, server_id, ts, &item.boot_id, &m.nics, require_tz(tz)?)?
            };
            task_rates = rates;
            let rx_bps = rates.map(|r| r.rx_bps);
            let tx_bps = rates.map(|r| r.tx_bps);

            tx.execute(
                "INSERT OR REPLACE INTO metrics_raw(
                    server_id, ts, cpu_pct, cpu_steal_pct, load1, load5, load15,
                    mem_total_bytes, mem_avail_bytes, mem_used_bytes, mem_used_pct,
                    swap_total_bytes, swap_used_bytes, swap_used_pct,
                    disk_total_bytes, disk_used_bytes, disk_avail_bytes, disk_used_pct,
                    rx_bps, tx_bps, uptime_secs
                ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21)",
                params![
                    server_id,
                    ts,
                    m.cpu_pct,
                    m.cpu_steal_pct,
                    m.load1,
                    m.load5,
                    m.load15,
                    m.mem_total_bytes as i64,
                    m.mem_avail_bytes as i64,
                    m.mem_used_bytes as i64,
                    m.mem_used_pct,
                    m.swap_total_bytes as i64,
                    m.swap_used_bytes as i64,
                    m.swap_used_pct,
                    m.disk_total_bytes.map(|v| v as i64),
                    m.disk_used_bytes.map(|v| v as i64),
                    m.disk_avail_bytes.map(|v| v as i64),
                    m.disk_used_pct,
                    rx_bps,
                    tx_bps,
                    m.uptime_secs as i64,
                ],
            )?;

            // Sync latest_disk_json or preserve previous disk snapshot when this tick skipped disks.
            let fresh_disk = match (
                m.disk_total_bytes,
                m.disk_used_bytes,
                m.disk_avail_bytes,
                m.disk_used_pct,
            ) {
                (Some(t), Some(u), Some(a), Some(p)) => Some(DiskSample {
                    disk_total_bytes: t,
                    disk_used_bytes: u,
                    disk_avail_bytes: a,
                    disk_used_pct: p,
                    disks: m.disks.clone().unwrap_or_default(),
                }),
                _ => None,
            };
            let (metrics_json, disk_json_opt) = if let Some(ref ds) = fresh_disk {
                task_disk = Some(ds.clone());
                let mj = to_json_text(m)?;
                let dj = to_json_text(ds)?;
                (mj, Some(dj))
            } else {
                let prev_row: Option<(Option<String>, Option<String>)> = tx
                    .query_row(
                        "SELECT latest_metrics_json, latest_disk_json FROM servers WHERE id=?1",
                        [server_id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?;
                let (prev_latest, prev_disk_str) = prev_row.unwrap_or((None, None));
                let mut merged = m.clone();
                if let Some(ds) =
                    prev_disk_str.and_then(|s| serde_json::from_str::<DiskSample>(&s).ok())
                {
                    merged.disk_total_bytes = Some(ds.disk_total_bytes);
                    merged.disk_used_bytes = Some(ds.disk_used_bytes);
                    merged.disk_avail_bytes = Some(ds.disk_avail_bytes);
                    merged.disk_used_pct = Some(ds.disk_used_pct);
                    merged.disks = Some(ds.disks);
                } else if let Some(prev_str) = prev_latest
                    && let Ok(prev_m) =
                        serde_json::from_str::<probe_core::ResourceMetrics>(&prev_str)
                {
                    merged.disk_total_bytes = prev_m.disk_total_bytes;
                    merged.disk_used_bytes = prev_m.disk_used_bytes;
                    merged.disk_avail_bytes = prev_m.disk_avail_bytes;
                    merged.disk_used_pct = prev_m.disk_used_pct;
                    merged.disks = prev_m.disks;
                }
                (to_json_text(&merged)?, None)
            };
            let rates_json_opt = rates.as_ref().map(to_json_text).transpose()?;
            tx.execute(
                "UPDATE servers SET
                    latest_metrics_json=?2,
                    latest_disk_json=COALESCE(?3, latest_disk_json),
                    latest_rates_json=COALESCE(?4, latest_rates_json)
                 WHERE id=?1",
                params![server_id, metrics_json, disk_json_opt, rates_json_opt],
            )?;
        }

        if let Some(ds) = &item.disk_sample {
            let disk_json = to_json_text(ds)?;
            tx.execute(
                "UPDATE servers SET latest_disk_json=?2 WHERE id=?1",
                params![server_id, disk_json],
            )?;
            let prev_latest: Option<String> = tx
                .query_row(
                    "SELECT latest_metrics_json FROM servers WHERE id=?1",
                    [server_id],
                    |r| r.get(0),
                )
                .optional()?
                .flatten();
            if let Some(prev_str) = prev_latest
                && let Ok(mut prev_m) =
                    serde_json::from_str::<probe_core::ResourceMetrics>(&prev_str)
            {
                prev_m.disk_total_bytes = Some(ds.disk_total_bytes);
                prev_m.disk_used_bytes = Some(ds.disk_used_bytes);
                prev_m.disk_avail_bytes = Some(ds.disk_avail_bytes);
                prev_m.disk_used_pct = Some(ds.disk_used_pct);
                prev_m.disks = Some(ds.disks.clone());
                let metrics_json = to_json_text(&prev_m)?;
                tx.execute(
                    "UPDATE servers SET latest_metrics_json=?2 WHERE id=?1",
                    params![server_id, metrics_json],
                )?;
            }
        }

        if let Some(tsamp) = &item.traffic_sample
            && let Some(rates) = apply_network_sample(
                tx,
                server_id,
                ts,
                &item.boot_id,
                &tsamp.nics,
                require_tz(tz)?,
            )?
        {
            let rates_json = to_json_text(&rates)?;
            tx.execute(
                "UPDATE servers SET latest_rates_json=?2 WHERE id=?1",
                params![server_id, rates_json],
            )?;
        }

        if let Some(round) = &item.net_quality_round {
            for s in &round.samples {
                tx.execute(
                    "INSERT INTO net_quality_samples(
                        server_id, ts, target_id, carrier, region, ip_version, method,
                        status, sent, received, loss_pct, min_ms, avg_ms, median_ms,
                        p95_ms, max_ms, jitter_ms, error
                    ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
                    params![
                        server_id,
                        round.ts.min(now),
                        &s.target_id,
                        &s.carrier,
                        &s.region,
                        s.ip_version as i64,
                        &s.method,
                        s.status.as_str(),
                        s.sent as i64,
                        s.received as i64,
                        s.loss_pct,
                        s.min_ms,
                        s.avg_ms,
                        s.median_ms,
                        s.p95_ms,
                        s.max_ms,
                        s.jitter_ms,
                        s.error.as_deref(),
                    ],
                )?;
            }
        }

        if let Some(obs) = &item.public_ips {
            tx.execute(
                "UPDATE servers SET ipv6_local_json=?2, ipv6_source=?3 WHERE id=?1",
                params![
                    server_id,
                    obs.local_ipv6
                        .as_ref()
                        .map(|ips| serde_json::json!(ips).to_string()),
                    obs.ipv6_source.map(|ip| ip.to_string())
                ],
            )?;
            if let Some(new_v4) = &obs.ipv4 {
                if cur_ipv4.as_deref() != Some(new_v4.as_str()) {
                    tx.execute(
                        "UPDATE ip_quality_snapshots SET is_current=0 WHERE server_id=?1 AND ip_version=4 AND is_current=1",
                        [server_id],
                    )?;
                    tx.execute(
                        "UPDATE servers SET ipv4=?2, ipv4_error=NULL, ipv4_changed_at=?3 WHERE id=?1",
                        params![server_id, new_v4, ts],
                    )?;
                    cur_ipv4 = Some(new_v4.clone());
                    if item.task_update.is_none() {
                        changed_ips.push((4, new_v4.clone()));
                    }
                    item_ip_changed = true;
                } else {
                    tx.execute(
                        "UPDATE servers SET ipv4_error=NULL WHERE id=?1",
                        [server_id],
                    )?;
                }
            } else if let Some(err) = &obs.ipv4_error {
                tx.execute(
                    "UPDATE servers SET ipv4_error=?2 WHERE id=?1",
                    params![server_id, err],
                )?;
            }

            if let Some(new_v6) = &obs.ipv6 {
                if cur_ipv6.as_deref() != Some(new_v6.as_str()) {
                    tx.execute(
                        "UPDATE ip_quality_snapshots SET is_current=0 WHERE server_id=?1 AND ip_version=6 AND is_current=1",
                        [server_id],
                    )?;
                    tx.execute(
                        "UPDATE servers SET ipv6=?2, ipv6_error=NULL, ipv6_changed_at=?3 WHERE id=?1",
                        params![server_id, new_v6, ts],
                    )?;
                    cur_ipv6 = Some(new_v6.clone());
                    if item.task_update.is_none() {
                        changed_ips.push((6, new_v6.clone()));
                    }
                    item_ip_changed = true;
                } else {
                    tx.execute(
                        "UPDATE servers SET ipv6_error=NULL WHERE id=?1",
                        [server_id],
                    )?;
                }
            } else if let Some(err) = &obs.ipv6_error {
                tx.execute(
                    "UPDATE servers SET ipv6_error=?2 WHERE id=?1",
                    params![server_id, err],
                )?;
            }
        }

        if let Some(checks) = &item.service_checks {
            for c in checks {
                if probe_core::services::find_service(&c.service_id).is_none() {
                    continue;
                }
                tx.execute("DELETE FROM service_checks WHERE server_id=?1 AND service_id=?2 AND ip_version=?3 AND checked_at=?4",params![server_id,c.service_id,c.ip_version,c.checked_at.min(now)])?;
                tx.execute(
                    "INSERT INTO service_checks(
                        server_id, service_id, category, ip_version, status, region,
                        http_status, detail, checked_at
                    ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        server_id,
                        &c.service_id,
                        &c.category,
                        c.ip_version as i64,
                        c.status.as_str(),
                        c.region.as_deref(),
                        c.http_status.map(|v| v as i64),
                        c.detail.as_deref(),
                        c.checked_at.min(now),
                    ],
                )?;
            }
        }

        if let Some(st) = &item.speedtest_result {
            let existing_state: Option<String> = tx
                .query_row(
                    "SELECT state FROM probe_tasks WHERE task_id=?1 AND server_id=?2",
                    params![&st.task_id, server_id],
                    |r| r.get(0),
                )
                .optional()?;
            let (effective_status, effective_err) =
                if existing_state.as_deref() == Some("cancelled") {
                    ("cancelled", st.error.as_deref().or(Some("已取消")))
                } else {
                    (st.status.as_str(), st.error.as_deref())
                };
            tx.execute(
                "INSERT OR REPLACE INTO speedtest_runs(
                    task_id, server_id, preset, status, download_mbps, upload_mbps,
                    bytes_downloaded, bytes_uploaded, duration_ms, provider, error, created_at
                ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    &st.task_id,
                    server_id,
                    st.preset.as_str(),
                    effective_status,
                    st.download_mbps,
                    st.upload_mbps,
                    st.bytes_downloaded as i64,
                    st.bytes_uploaded as i64,
                    st.duration_ms as i64,
                    &st.provider,
                    effective_err,
                    now,
                ],
            )?;
        }

        let seen_at = now;
        if let Some(tu) = &item.task_update {
            // Protect terminal states (cancelled / completed / failed) from late agent overwrites.
            let active: Option<String> = tx.query_row(
                "SELECT task_json FROM probe_tasks WHERE task_id=?1 AND server_id=?2 AND state IN ('pending','dispatched','running')",
                params![tu.task_id, server_id],
                |r| r.get(0),
            ).optional()?;
            if let Some(task) = active {
                // Keep the exact manual result, even if a scheduled report arrives before the next GET.
                use probe_core::TaskType;
                use serde_json::json;
                let result = match serde_json::from_str::<TaskType>(&task) {
                    Ok(TaskType::ServiceCheck {
                        service_id,
                        ip_version,
                    }) => {
                        let checks: Vec<_> = item
                            .service_checks
                            .iter()
                            .flatten()
                            .filter(|c| {
                                probe_core::services::find_service(&c.service_id).is_some()
                                    && service_id.as_ref().is_none_or(|s| s == &c.service_id)
                                    && ip_version.is_none_or(|v| v == c.ip_version)
                            })
                            .collect();
                        json!({"service_checks":checks})
                    }
                    Ok(TaskType::CollectMetrics) => {
                        json!({
                            "latest_metrics": item.metrics,
                            "latest_disk": task_disk,
                            "latest_rates": task_rates,
                            "last_seen_at": seen_at
                        })
                    }
                    Ok(TaskType::PublicIp) => {
                        json!({
                            "public_ips": item.public_ips,
                            "ip_changed": item_ip_changed,
                            "last_seen_at": seen_at
                        })
                    }
                    Ok(TaskType::Speedtest { .. }) => {
                        json!({"speedtest": item.speedtest_result, "created_at": now})
                    }
                    _ => json!({}),
                };
                tx.execute(
                    "UPDATE probe_tasks SET state=?2, message=?3, updated_at=?4, result_json=?6 WHERE task_id=?1 AND server_id=?5",
                    params![
                        &tu.task_id,
                        tu.state.as_str(),
                        tu.message.as_deref(),
                        now,
                        server_id,
                        result.to_string()
                    ],
                )?;
                updated_task_ids.push(tu.task_id.clone());
                last_task_result = Some(result);
            }
        }
    }

    let (config_version, send_cfg) = if let Some(cfg) = cached_config {
        let send = match client_config_version {
            Some(v) if v == cfg.config_version => None,
            _ => Some(cfg.clone()),
        };
        (cfg.config_version, send)
    } else {
        let cfg = load_agent_config(tx)?;
        let ver = cfg.config_version;
        let send = match client_config_version {
            Some(v) if v == ver => None,
            _ => Some(cfg),
        };
        (ver, send)
    };
    Ok(IngestOutcome {
        ack: ReportAck {
            accepted,
            deduplicated,
            config_version,
            server_time: now,
            config: send_cfg,
            pending_tasks: Vec::new(),
            cancelled_task_ids: Vec::new(),
        },
        changed_ips,
        updated_task_ids,
        last_task_result,
    })
}
