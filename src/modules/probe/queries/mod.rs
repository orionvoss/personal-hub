//! Fast read queries for overview cards, detail tabs, comparison, and settings.

mod series;

pub(crate) use series::{get_metrics_series, get_net_quality};

use super::{
    billing::format_price_scaled,
    ip_quality::IP_PROVIDERS,
    runtime::expire_stale_tasks,
    storage::{ProbeDb, load_agent_config},
    traffic::{IntervalRates, compute_billed_bytes, current_billing_cycle, date_in_tz},
};
use chrono::Duration as ChronoDuration;
use chrono_tz::Tz;
use probe_core::{
    DiskSample, ResourceMetrics, StaticInfo, net_quality::NET_TARGETS, services::SERVICES,
    sysinfo::round2, unix_now_secs,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

pub(super) fn is_measurable_net_status(status: &str) -> bool {
    matches!(status, "ok" | "timeout")
}

/// Sample-count-weighted median. Reduces to the exact standard median when all weights are equal.
pub(super) fn weighted_median(pairs: &mut [(f64, u64)]) -> Option<f64> {
    let mut valid: Vec<(f64, u64)> = pairs
        .iter()
        .copied()
        .filter(|(v, w)| v.is_finite() && *w > 0)
        .collect();
    if valid.is_empty() {
        return None;
    }
    valid.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total: u128 = valid.iter().map(|(_, w)| *w as u128).sum();
    if total == 0 {
        return None;
    }
    let mut cum = 0u128;
    let half_lo = total.div_ceil(2);
    let half_hi = total / 2 + 1;
    let mut lo_val = None;
    let mut hi_val = None;
    for (v, w) in valid {
        cum += w as u128;
        if lo_val.is_none() && cum >= half_lo {
            lo_val = Some(v);
        }
        if hi_val.is_none() && cum >= half_hi {
            hi_val = Some(v);
            break;
        }
    }
    match (lo_val, hi_val) {
        (Some(a), Some(b)) => Some(round2((a + b) / 2.0)),
        (Some(a), None) => Some(round2(a)),
        _ => None,
    }
}

fn is_online(last_seen: Option<i64>, now: i64, timeout_secs: u64) -> bool {
    match last_seen {
        Some(ts) => now.saturating_sub(ts) <= timeout_secs as i64,
        None => false,
    }
}

struct ServerSummaryRow {
    id: String,
    name: String,
    region_code: String,
    region_label: String,
    notes: String,
    is_local: bool,
    enabled: bool,
    sort_order: i64,
    revoked: bool,
    registered: bool,
    agent_version: Option<String>,
    last_seen_at: Option<i64>,
    static_info: Option<StaticInfo>,
    latest_metrics: Option<ResourceMetrics>,
    latest_rates: Option<IntervalRates>,
    latest_disk: Option<DiskSample>,
    ipv4: Option<String>,
    ipv6: Option<String>,
    ipv4_error: Option<String>,
    ipv6_error: Option<String>,
    traffic_quota_bytes: Option<u64>,
    traffic_reset_day: u32,
    traffic_mode: String,
    local_ipv6: Option<Value>,
    ipv6_source: Option<String>,
    renewal_price_scaled: Option<i64>,
    currency: String,
    billing_cycle: Option<String>,
    expires_at: Option<String>,
}

const SERVER_SELECT_COLS: &str =
    "id, name, region_code, region_label, notes, ipv6_local_json, ipv6_source,
                is_local, enabled, sort_order, revoked, device_token_hash IS NOT NULL,
                agent_version, last_seen_at, static_info_json, latest_metrics_json,
                latest_rates_json, latest_disk_json, ipv4, ipv6, ipv4_error, ipv6_error,
                traffic_quota_bytes, traffic_reset_day, traffic_mode,
                renewal_price_scaled, currency, billing_cycle, expires_at";

fn map_server_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ServerSummaryRow> {
    let si_s: Option<String> = r.get(14)?;
    let lm_s: Option<String> = r.get(15)?;
    let lr_s: Option<String> = r.get(16)?;
    let ld_s: Option<String> = r.get(17)?;
    Ok(ServerSummaryRow {
        id: r.get(0)?,
        name: r.get(1)?,
        region_code: r.get(2)?,
        region_label: r.get(3)?,
        notes: r.get(4)?,
        local_ipv6: r
            .get::<_, Option<String>>(5)?
            .and_then(|s| serde_json::from_str(&s).ok()),
        ipv6_source: r.get(6)?,
        is_local: r.get::<_, i64>(7)? != 0,
        enabled: r.get::<_, i64>(8)? != 0,
        sort_order: r.get(9)?,
        revoked: r.get::<_, i64>(10)? != 0,
        registered: r.get::<_, i64>(11)? != 0,
        agent_version: r.get(12)?,
        last_seen_at: r.get(13)?,
        static_info: si_s.and_then(|s| serde_json::from_str(&s).ok()),
        latest_metrics: lm_s.and_then(|s| serde_json::from_str(&s).ok()),
        latest_rates: lr_s.and_then(|s| serde_json::from_str(&s).ok()),
        latest_disk: ld_s.and_then(|s| serde_json::from_str(&s).ok()),
        ipv4: r.get(18)?,
        ipv6: r.get(19)?,
        ipv4_error: r.get(20)?,
        ipv6_error: r.get(21)?,
        traffic_quota_bytes: r.get::<_, Option<i64>>(22)?.map(|v| v.max(0) as u64),
        traffic_reset_day: r.get::<_, i64>(23)?.clamp(1, 31) as u32,
        traffic_mode: r.get(24)?,
        renewal_price_scaled: r.get(25)?,
        currency: r.get(26)?,
        billing_cycle: r.get(27)?,
        expires_at: r.get(28)?,
    })
}

fn load_server_rows(conn: &Connection) -> rusqlite::Result<Vec<ServerSummaryRow>> {
    let sql = format!(
        "SELECT {SERVER_SELECT_COLS} FROM servers ORDER BY sort_order ASC, is_local DESC, name COLLATE NOCASE ASC"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map([], map_server_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

fn load_server_row(
    conn: &Connection,
    server_id: &str,
) -> rusqlite::Result<Option<ServerSummaryRow>> {
    let sql = format!("SELECT {SERVER_SELECT_COLS} FROM servers WHERE id=?1");
    conn.query_row(&sql, [server_id], map_server_row).optional()
}

#[derive(Default)]
struct CarrierRound {
    delays: Vec<(f64, u64)>,
    sent: u64,
    failed: u64,
    statuses: std::collections::BTreeSet<String>,
}

pub(super) fn carrier_history(
    conn: &Connection,
    id: &str,
    limit: i64,
) -> rusqlite::Result<Vec<Value>> {
    let mut stmt = conn.prepare_cached(
        "SELECT ts,carrier,status,sent,received,median_ms FROM net_quality_samples
         WHERE server_id=?1 AND ts IN (
            SELECT DISTINCT ts FROM net_quality_samples WHERE server_id=?1 ORDER BY ts DESC LIMIT ?2
         )",
    )?;
    let mut rows = stmt.query(params![id, limit])?;
    let mut rounds: BTreeMap<i64, BTreeMap<String, CarrierRound>> = BTreeMap::new();
    while let Some(row) = rows.next()? {
        let round = rounds.entry(row.get(0)?).or_default();
        let sample = round.entry(row.get(1)?).or_default();
        let status: String = row.get(2)?;
        if is_measurable_net_status(&status) {
            let sent = row.get::<_, i64>(3)?.max(0) as u64;
            let received = row.get::<_, i64>(4)?.max(0) as u64;
            sample.sent += sent;
            sample.failed += sent.saturating_sub(received);
            if status == "ok"
                && let Some(ms) = row.get(5)?
            {
                sample.delays.push((ms, received));
            }
        }
        sample.statuses.insert(status);
    }
    Ok(rounds
        .into_iter()
        .map(|(ts, carriers)| {
            let mut round = json!({"ts":ts});
            for (carrier, mut s) in carriers {
                let median = weighted_median(&mut s.delays);
                let failure = (s.sent > 0).then(|| round2(100.0 * s.failed as f64 / s.sent as f64));
                round[carrier] = json!({"ms":median, "fail_pct":failure, "statuses":s.statuses});
            }
            round
        })
        .collect())
}

pub(super) fn latest_medians(history: &[Value]) -> Value {
    let latest = history.last().unwrap_or(&Value::Null);
    json!({"checked_at":latest["ts"], "telecom":latest["telecom"]["ms"],
           "unicom":latest["unicom"]["ms"], "mobile":latest["mobile"]["ms"]})
}

fn cycle_traffic_stats(
    conn: &Connection,
    server_id: &str,
    reset_day: u32,
    mode: &str,
    quota_bytes: Option<u64>,
    now: i64,
    tz: Tz,
) -> rusqlite::Result<Value> {
    let today = date_in_tz(now, tz);
    let (start, end) = current_billing_cycle(today, reset_day);
    let start_s = start.format("%Y-%m-%d").to_string();
    let end_s = end.format("%Y-%m-%d").to_string();

    let (rx, tx): (i64, i64) = conn
        .prepare_cached(
            "SELECT COALESCE(SUM(rx_bytes),0), COALESCE(SUM(tx_bytes),0)
             FROM traffic_daily WHERE server_id=?1 AND day>=?2 AND day<=?3",
        )?
        .query_row(params![server_id, &start_s, &end_s], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    let rx_u = rx.max(0) as u64;
    let tx_u = tx.max(0) as u64;
    let billed = compute_billed_bytes(rx_u, tx_u, mode);
    let elapsed_days = (today - start).num_days().max(0) + 1;
    let total_days = (end - start).num_days().max(0) + 1;
    let projected = if elapsed_days > 0 {
        ((billed as u128 * total_days as u128) / elapsed_days as u128) as u64
    } else {
        billed
    };

    let (used_pct, remaining_bytes) = match quota_bytes {
        Some(q) if q > 0 => (
            Some(round2((billed as f64 / q as f64) * 100.0).min(999.99)),
            Some(q.saturating_sub(billed)),
        ),
        _ => (None, None),
    };

    Ok(json!({
        "cycle_start": start_s,
        "cycle_end": end_s,
        "reset_day": reset_day,
        "mode": mode,
        "rx_bytes": rx_u,
        "tx_bytes": tx_u,
        "billed_bytes": billed,
        "quota_bytes": quota_bytes,
        "used_pct": used_pct,
        "remaining_bytes": remaining_bytes,
        "projected_bytes": projected,
        "elapsed_days": elapsed_days,
        "total_days": total_days,
    }))
}

pub(crate) async fn get_overview(
    db: &ProbeDb,
    tz: Tz,
    offline_timeout_secs: u64,
    health: Value,
) -> Result<Value, String> {
    let now = unix_now_secs();
    db.call("query probe overview", move |conn| {
        let rows = load_server_rows(conn)?;
        let mut online_count = 0usize;
        let mut offline_count = 0usize;
        let mut cards = Vec::with_capacity(rows.len());

        for r in rows {
            let online = !r.revoked && is_online(r.last_seen_at, now, offline_timeout_secs);
            if online {
                online_count += 1;
            } else {
                offline_count += 1;
            }
            let history = carrier_history(conn, &r.id, 30)?;
            let traffic = if r.traffic_quota_bytes.is_some() {
                Some(cycle_traffic_stats(
                    conn,
                    &r.id,
                    r.traffic_reset_day,
                    &r.traffic_mode,
                    r.traffic_quota_bytes,
                    now,
                    tz,
                )?)
            } else {
                None
            };

            let cpu_cores = r.static_info.as_ref().map(|s| s.cpu_cores);
            let mem_total = r
                .latest_metrics
                .as_ref()
                .map(|m| m.mem_total_bytes)
                .or_else(|| r.static_info.as_ref().map(|s| s.mem_total_bytes));
            let disk_total = r
                .latest_disk
                .as_ref()
                .map(|d| d.disk_total_bytes)
                .or_else(|| r.latest_metrics.as_ref().and_then(|m| m.disk_total_bytes));

            cards.push(json!({
                "id": r.id,
                "name": r.name,
                "region_code": r.region_code,
                "region_label": r.region_label,
                "is_local": r.is_local,
                "revoked": r.revoked,
                "registered": r.registered,
                "online": online,
                "agent_version": r.agent_version,
                "last_seen_at": r.last_seen_at,
                "specs": {
                    "cpu_cores": cpu_cores,
                    "mem_total_bytes": mem_total,
                    "disk_total_bytes": disk_total,
                },
                "metrics": r.latest_metrics.as_ref().map(|m| json!({
                    "cpu_pct": m.cpu_pct,
                    "mem_used_pct": m.mem_used_pct,
                    "swap_used_pct": m.swap_used_pct,
                    "swap_total_bytes": m.swap_total_bytes,
                    "disk_used_pct": m.disk_used_pct.or_else(|| r.latest_disk.as_ref().map(|d| d.disk_used_pct)),
                    "uptime_secs": m.uptime_secs,
                })),
                "latest_disk": r.latest_disk,
                "rates": r.latest_rates,
                "traffic": traffic,
                "net_medians": latest_medians(&history),
                "net_history": history,
                "sort_order": r.sort_order,
            }));
        }

        Ok(json!({
            "server_time": now,
            "time_zone": tz.name(),
            "offline_timeout_secs": offline_timeout_secs,
            "counts": {
                "total": online_count + offline_count,
                "online": online_count,
                "offline": offline_count,
            },
            "health": health,
            "servers": cards,
        }))
    })
    .await
}

pub(crate) fn ip_rows(conn: &Connection, id: &str) -> rusqlite::Result<Vec<Value>> {
    // Current IP quality snapshots (IPv4 & IPv6 separate)
    let mut stmt_ip = conn.prepare(
        "SELECT id,ip_version, ip, kind, source, status, score, score_scale, risk_level, checked_at, payload_json, error
         FROM ip_quality_snapshots
         WHERE server_id=?1 AND is_current=1
         ORDER BY ip_version, source",
    )?;
    stmt_ip
        .query_map([id], |row| {
            let p_str: String = row.get(10)?;
            Ok(json!({
                "snapshot_id":row.get::<_,i64>(0)?, "ip_version": row.get::<_, i64>(1)?,
                "ip": row.get::<_, String>(2)?,
                "kind": row.get::<_, String>(3)?,
                "source": row.get::<_, String>(4)?,
                "status": row.get::<_, String>(5)?,
                "score": row.get::<_, Option<i64>>(6)?,
                "score_scale": row.get::<_, Option<String>>(7)?,
                "risk_level": row.get::<_, Option<String>>(8)?,
                "checked_at": row.get::<_, i64>(9)?,
                "payload": serde_json::from_str::<Value>(&p_str).unwrap_or_else(|_| json!({})),
                "error": row.get::<_, Option<String>>(11)?,
            }))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()
}

pub(crate) async fn get_server_detail(
    db: &ProbeDb,
    server_id: &str,
    tz: Tz,
    offline_timeout_secs: u64,
) -> Result<Option<Value>, String> {
    let sid = server_id.to_owned();
    let now = unix_now_secs();
    db.call("query probe server detail", move |conn| {
        let Some(r) = load_server_row(conn, &sid)? else {
            return Ok(None);
        };
        let online = !r.revoked && is_online(r.last_seen_at, now, offline_timeout_secs);
        let traffic = cycle_traffic_stats(
            conn,
            &r.id,
            r.traffic_reset_day,
            &r.traffic_mode,
            r.traffic_quota_bytes,
            now,
            tz,
        )?;
        let (today_rx, today_tx) = {
            let today = date_in_tz(now, tz).format("%Y-%m-%d").to_string();
            conn.query_row(
                "SELECT COALESCE(rx_bytes,0), COALESCE(tx_bytes,0) FROM traffic_daily WHERE server_id=?1 AND day=?2",
                params![&r.id, &today],
                |row| Ok((row.get::<_, i64>(0)?.max(0) as u64, row.get::<_, i64>(1)?.max(0) as u64)),
            )
            .optional()?
            .unwrap_or((0, 0))
        };
        let (yest_rx, yest_tx) = {
            let yest = (date_in_tz(now, tz) - ChronoDuration::days(1))
                .format("%Y-%m-%d")
                .to_string();
            conn.query_row(
                "SELECT COALESCE(rx_bytes,0), COALESCE(tx_bytes,0) FROM traffic_daily WHERE server_id=?1 AND day=?2",
                params![&r.id, &yest],
                |row| Ok((row.get::<_, i64>(0)?.max(0) as u64, row.get::<_, i64>(1)?.max(0) as u64)),
            )
            .optional()?
            .unwrap_or((0, 0))
        };

        let mut stmt_daily = conn.prepare(
            "SELECT day, rx_bytes, tx_bytes FROM traffic_daily WHERE server_id=?1 ORDER BY day DESC LIMIT 90",
        )?;
        let daily_history: Vec<Value> = stmt_daily
            .query_map([&r.id], |row| {
                Ok(json!({
                    "day": row.get::<_, String>(0)?,
                    "rx_bytes": row.get::<_, i64>(1)?.max(0) as u64,
                    "tx_bytes": row.get::<_, i64>(2)?.max(0) as u64,
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let mut stmt_monthly = conn.prepare(
            "SELECT substr(day,1,7) AS month, SUM(rx_bytes), SUM(tx_bytes)
             FROM traffic_daily WHERE server_id=?1 GROUP BY month ORDER BY month DESC LIMIT 24",
        )?;
        let monthly_history: Vec<Value> = stmt_monthly
            .query_map([&r.id], |row| {
                Ok(json!({
                    "month": row.get::<_, String>(0)?,
                    "rx_bytes": row.get::<_, i64>(1)?.max(0) as u64,
                    "tx_bytes": row.get::<_, i64>(2)?.max(0) as u64,
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        // Latest service checks per (service_id, ip_version)
        let mut stmt_svc = conn.prepare(
            "SELECT sc.service_id, sc.category, sc.ip_version, sc.status, sc.region, sc.http_status, sc.detail, sc.checked_at
             FROM service_checks sc
             INNER JOIN (
               SELECT service_id, ip_version, MAX(checked_at) AS max_ts
               FROM service_checks WHERE server_id=?1 GROUP BY service_id, ip_version
             ) latest ON sc.service_id=latest.service_id AND sc.ip_version=latest.ip_version AND sc.checked_at=latest.max_ts
             WHERE sc.server_id=?1 AND sc.service_id!='copilot'
             AND sc.checked_at >= COALESCE((SELECT CASE sc.ip_version WHEN 4 THEN ipv4_changed_at ELSE ipv6_changed_at END FROM servers WHERE id=?1),0)
             ORDER BY sc.category, sc.service_id, sc.ip_version, sc.id DESC",
        )?;
        let service_checks: Vec<Value> = stmt_svc
            .query_map([&r.id], |row| {
                Ok(json!({
                    "service_id": row.get::<_, String>(0)?,
                    "category": row.get::<_, String>(1)?,
                    "ip_version": row.get::<_, i64>(2)?,
                    "status": row.get::<_, String>(3)?,
                    "region": row.get::<_, Option<String>>(4)?,
                    "http_status": row.get::<_, Option<i64>>(5)?,
                    "detail": row.get::<_, Option<String>>(6)?,
                    "checked_at": row.get::<_, i64>(7)?,
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let ip_rows = ip_rows(conn, &r.id)?;
        let mut stmt_ip_hist = conn.prepare(
            "SELECT ip_version, ip, MIN(checked_at) AS first_seen, MAX(checked_at) AS last_seen
             FROM ip_quality_snapshots WHERE server_id=?1
             GROUP BY ip_version, ip ORDER BY last_seen DESC LIMIT 20",
        )?;
        let ip_history: Vec<Value> = stmt_ip_hist
            .query_map([&r.id], |row| {
                Ok(json!({
                    "ip_version": row.get::<_, i64>(0)?,
                    "ip": row.get::<_, String>(1)?,
                    "first_seen": row.get::<_, i64>(2)?,
                    "last_seen": row.get::<_, i64>(3)?,
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let mut stmt_st = conn.prepare(
            "SELECT task_id, preset, status, download_mbps, upload_mbps, bytes_downloaded, bytes_uploaded, duration_ms, provider, error, created_at
             FROM speedtest_runs WHERE server_id=?1 ORDER BY created_at DESC LIMIT 10",
        )?;
        let speedtests: Vec<Value> = stmt_st
            .query_map([&r.id], |row| {
                Ok(json!({
                    "task_id": row.get::<_, String>(0)?,
                    "preset": row.get::<_, String>(1)?,
                    "status": row.get::<_, String>(2)?,
                    "download_mbps": row.get::<_, Option<f64>>(3)?,
                    "upload_mbps": row.get::<_, Option<f64>>(4)?,
                    "bytes_downloaded": row.get::<_, i64>(5)?.max(0) as u64,
                    "bytes_uploaded": row.get::<_, i64>(6)?.max(0) as u64,
                    "duration_ms": row.get::<_, i64>(7)?.max(0) as u64,
                    "provider": row.get::<_, String>(8)?,
                    "error": row.get::<_, Option<String>>(9)?,
                    "created_at": row.get::<_, i64>(10)?,
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let read_tasks = |conn: &Connection, server_id: &str| -> rusqlite::Result<(Vec<Value>, bool)> {
            let mut stmt_tasks = conn.prepare_cached(
                "SELECT task_id, task_json, state, message, created_at, updated_at
                 FROM probe_tasks WHERE server_id=?1 AND json_extract(task_json,'$.service_id') IS NOT 'copilot' ORDER BY created_at DESC LIMIT 15",
            )?;
            let mut has_active = false;
            let list = stmt_tasks
                .query_map([server_id], |row| {
                    let tj: String = row.get(1)?;
                    let st: String = row.get(2)?;
                    if matches!(st.as_str(), "pending" | "dispatched" | "running") {
                        has_active = true;
                    }
                    Ok(json!({
                        "task_id": row.get::<_, String>(0)?,
                        "task": serde_json::from_str::<Value>(&tj).unwrap_or_else(|_| json!({})),
                        "state": st,
                        "message": row.get::<_, Option<String>>(3)?,
                        "created_at": row.get::<_, i64>(4)?,
                        "updated_at": row.get::<_, i64>(5)?,
                    }))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok((list, has_active))
        };
        let (mut tasks, has_active) = read_tasks(conn, &r.id)?;
        if has_active && expire_stale_tasks(conn, now)? > 0 {
            tasks = read_tasks(conn, &r.id)?.0;
        }

        let medians = latest_medians(&carrier_history(conn, &r.id, 1)?);

        Ok(Some(json!({
            "server_time": now,
            "time_zone": tz.name(),
            "server": {
                "id": r.id,
                "name": r.name,
                "region_code": r.region_code,
                "region_label": r.region_label,
                "local_ipv6": r.local_ipv6,
                "ipv6_source": r.ipv6_source,
                "notes": r.notes,
                "is_local": r.is_local,
                "enabled": r.enabled,
                "sort_order": r.sort_order,
                "revoked": r.revoked,
                "registered": r.registered,
                "online": online,
                "agent_version": r.agent_version,
                "last_seen_at": r.last_seen_at,
                "ipv4": r.ipv4,
                "ipv6": r.ipv6,
                "ipv4_error": r.ipv4_error,
                "ipv6_error": r.ipv6_error,
                "traffic_quota_bytes": r.traffic_quota_bytes,
                "traffic_reset_day": r.traffic_reset_day,
                "traffic_mode": r.traffic_mode,
                "billing": {
                    "price": r.renewal_price_scaled.map(format_price_scaled),
                    "currency": r.currency,
                    "cycle": r.billing_cycle,
                    "expires_at": r.expires_at,
                },
            },
            "static_info": r.static_info,
            "latest_metrics": r.latest_metrics,
            "latest_disk": r.latest_disk,
            "latest_rates": r.latest_rates,
            "net_medians": medians,
            "traffic": {
                "cycle": traffic,
                "today": { "rx_bytes": today_rx, "tx_bytes": today_tx },
                "yesterday": { "rx_bytes": yest_rx, "tx_bytes": yest_tx },
                "daily": daily_history,
                "monthly": monthly_history,
            },
            "service_checks": service_checks,
            "service_catalog": SERVICES.iter().map(|s| json!({
                "id": s.id,
                "label": s.label,
                "category": s.category,
                "supports_ipv4": s.supports_ipv4,
                "supports_ipv6": s.supports_ipv6,
                "note": s.note,
            })).collect::<Vec<_>>(),
            "ip_quality": {
                "current": ip_rows,
                "history": ip_history,
                "providers": IP_PROVIDERS,
            },
            "speedtests": speedtests,
            "tasks": tasks,
        })))
    })
    .await
}

pub(crate) async fn get_compare(
    db: &ProbeDb,
    ids: &[String],
    tz: Tz,
    offline_timeout_secs: u64,
) -> Result<Value, String> {
    let id_set: std::collections::BTreeSet<String> = ids.iter().cloned().collect();
    let now = unix_now_secs();
    db.call("query compare", move |conn| {
        let rows = load_server_rows(conn)?;
        let mut items = Vec::new();
        for r in rows {
            if !id_set.is_empty() && !id_set.contains(&r.id) {
                continue;
            }
            let online = !r.revoked && is_online(r.last_seen_at, now, offline_timeout_secs);
            let medians = latest_medians(&carrier_history(conn, &r.id, 1)?);
            let traffic = cycle_traffic_stats(
                conn,
                &r.id,
                r.traffic_reset_day,
                &r.traffic_mode,
                r.traffic_quota_bytes,
                now,
                tz,
            )?;

            let mut stmt_loss = conn.prepare(
                "SELECT carrier, SUM(MAX(sent - received, 0)), SUM(sent) FROM net_quality_samples
                 WHERE server_id=?1 AND ts>=?2 AND status IN ('ok', 'timeout') AND sent > 0
                 GROUP BY carrier",
            )?;
            let mut losses: HashMap<String, f64> = HashMap::new();
            for row in stmt_loss.query_map(params![&r.id, now - 86_400], |row| {
                let c: String = row.get(0)?;
                let failed = row.get::<_, i64>(1)?.max(0) as u64;
                let sent = row.get::<_, i64>(2)?.max(0) as u64;
                Ok((c, failed, sent))
            })? {
                let (c, failed, sent) = row?;
                if sent > 0 {
                    losses.insert(c, round2((failed as f64 / sent as f64) * 100.0));
                }
            }

            let mut stmt_ip = conn.prepare(
                "SELECT ip_version, source, status, score, risk_level, payload_json
                 FROM ip_quality_snapshots WHERE server_id=?1 AND is_current=1 AND kind='risk'
                 AND ip=(SELECT CASE ip_version WHEN 4 THEN CASE WHEN ipv4_error IS NULL THEN ipv4 END
                      ELSE CASE WHEN ipv6_error IS NULL THEN ipv6 END END FROM servers WHERE id=?1)",
            )?;
            let ip_risks: Vec<Value> = stmt_ip
                .query_map([&r.id], |row| {
                    let pj: String = row.get(5)?;
                    let parsed = serde_json::from_str::<Value>(&pj).ok();
                    Ok(json!({
                        "ip_version": row.get::<_, i64>(0)?,
                        "source": row.get::<_, String>(1)?,
                        "status": row.get::<_, String>(2)?,
                        "score": row.get::<_, Option<i64>>(3)?,
                        "risk_level": row.get::<_, Option<String>>(4)?,
                        "is_datacenter": parsed.as_ref().and_then(|v| v["is_datacenter"].as_bool()),
                        "is_residential": parsed.as_ref().and_then(|v| v["is_residential"].as_bool()),
                    }))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;

            let mut stmt_svc = conn.prepare(
                "SELECT service_id, ip_version, status, region FROM service_checks
                 WHERE server_id=?1 AND service_id!='copilot'
                 AND checked_at >= COALESCE((SELECT CASE service_checks.ip_version WHEN 4 THEN ipv4_changed_at ELSE ipv6_changed_at END FROM servers WHERE id=?1),0)
                 ORDER BY checked_at DESC LIMIT 200",
            )?;
            let mut svc_map: BTreeMap<String, Value> = BTreeMap::new();
            for row in stmt_svc.query_map([&r.id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            })? {
                let (sid, ipv, st, reg) = row?;
                let key = format!("{sid}:v{ipv}");
                svc_map.entry(key).or_insert_with(|| json!({
                    "service_id": sid, "ip_version": ipv, "status": st, "region": reg
                }));
            }

            items.push(json!({
                "id": r.id,
                "name": r.name,
                "region_code": r.region_code,
                "region_label": r.region_label,
                "online": online,
                "specs": {
                    "cpu_cores": r.static_info.as_ref().map(|s| s.cpu_cores),
                    "mem_total_bytes": r.latest_metrics.as_ref().map(|m| m.mem_total_bytes),
                    "disk_total_bytes": r.latest_disk.as_ref().map(|d| d.disk_total_bytes).or_else(|| r.latest_metrics.as_ref().and_then(|m| m.disk_total_bytes)),
                },
                "metrics": r.latest_metrics.as_ref().map(|m| json!({
                    "cpu_pct": m.cpu_pct,
                    "mem_used_pct": m.mem_used_pct,
                    "disk_used_pct": m.disk_used_pct.or_else(|| r.latest_disk.as_ref().map(|d| d.disk_used_pct)),
                })),
                "net": {
                    "telecom_ms": medians["telecom"],
                    "telecom_loss": losses.get("telecom").copied(),
                    "unicom_ms": medians["unicom"],
                    "unicom_loss": losses.get("unicom").copied(),
                    "mobile_ms": medians["mobile"],
                    "mobile_loss": losses.get("mobile").copied(),
                },
                "traffic": traffic,
                "ip_risks": ip_risks,
                "services": svc_map.into_values().collect::<Vec<_>>(),
            }));
        }
        Ok(json!({ "servers": items }))
    })
    .await
}

pub(crate) async fn get_settings(db: &ProbeDb, health: Value) -> Result<Value, String> {
    let db_bytes = std::fs::metadata(db.path()).map(|m| m.len()).unwrap_or(0);
    db.call("query probe settings", move |conn| {
        let cfg = load_agent_config(conn)?;
        let mut stmt = conn.prepare("SELECT provider, hint, updated_at FROM probe_api_keys")?;
        let keys: HashMap<String, (String, i64)> = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    (r.get::<_, String>(1)?, r.get::<_, i64>(2)?),
                ))
            })?
            .collect::<rusqlite::Result<HashMap<_, _>>>()?;

        let providers: Vec<Value> = IP_PROVIDERS
            .iter()
            .map(|p| {
                let k = keys.get(p.id);
                json!({
                    "id": p.id,
                    "label": p.label,
                    "kind": p.kind,
                    "requires_key": p.requires_key,
                    "supports_optional_key": p.supports_optional_key,
                    "score_scale": p.score_scale,
                    "free_tier_note": p.free_tier_note,
                    "configured": k.is_some(),
                    "hint": k.map(|(h, _)| h.clone()),
                    "updated_at": k.map(|(_, ts)| *ts),
                })
            })
            .collect();

        let raw_count: i64 = conn.query_row("SELECT COUNT(*) FROM metrics_raw", [], |r| r.get(0))?;
        let net_count: i64 =
            conn.query_row("SELECT COUNT(*) FROM net_quality_samples", [], |r| r.get(0))?;
        let svc_count: i64 =
            conn.query_row("SELECT COUNT(*) FROM service_checks", [], |r| r.get(0))?;

        Ok(json!({
            "config": cfg,
            "net_targets": NET_TARGETS.iter().map(|t| json!({
                "id": t.id, "label": t.label, "carrier": t.carrier, "region": t.region, "ip_version": t.ip_version, "addr": t.addr, "default_enabled": t.default_enabled
            })).collect::<Vec<_>>(),
            "services": SERVICES.iter().map(|s| json!({
                "id": s.id, "label": s.label, "category": s.category, "supports_ipv4": s.supports_ipv4, "supports_ipv6": s.supports_ipv6, "note": s.note
            })).collect::<Vec<_>>(),
            "ip_providers": providers,
            "health": health,
            "db_stats": {
                "file_bytes": db_bytes,
                "metrics_raw_rows": raw_count,
                "net_quality_rows": net_count,
                "service_checks_rows": svc_count,
            },
        }))
    })
    .await
}
