//! Fast read queries for overview cards, detail tabs, time-series charts, comparison, and billing.

use super::{
    billing::{
        BillingCycle, ServerBillingRecord, format_price_scaled, remaining_days, summarize_billing,
    },
    ip_quality::IP_PROVIDERS,
    storage::{ProbeDb, load_agent_config},
    traffic::{IntervalRates, compute_billed_bytes, current_billing_cycle, date_in_tz},
};
use chrono::{DateTime, Duration as ChronoDuration, Timelike};
use chrono_tz::Tz;
use probe_core::{
    ResourceMetrics, StaticInfo, net_quality::NET_TARGETS, services::SERVICES, sysinfo::round2,
    unix_now_secs,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

fn median_f64(values: &mut [f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(|a, b| a.total_cmp(b));
    let n = values.len();
    Some(if n % 2 == 1 {
        round2(values[n / 2])
    } else {
        round2((values[n / 2 - 1] + values[n / 2]) / 2.0)
    })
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
    group_name: String,
    provider: String,
    plan_name: String,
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
    ipv4: Option<String>,
    ipv6: Option<String>,
    ipv4_error: Option<String>,
    ipv6_error: Option<String>,
    traffic_quota_bytes: Option<u64>,
    traffic_reset_day: u32,
    traffic_mode: String,
    purchase_price_scaled: Option<i64>,
    renewal_price_scaled: Option<i64>,
    currency: String,
    billing_cycle: Option<String>,
    purchased_at: Option<String>,
    expires_at: Option<String>,
    auto_renew: bool,
    billing_notes: String,
}

fn load_server_rows(conn: &Connection) -> rusqlite::Result<Vec<ServerSummaryRow>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, region_code, region_label, group_name, provider, plan_name, notes,
                is_local, enabled, sort_order, revoked, device_token_hash IS NOT NULL,
                agent_version, last_seen_at, static_info_json, latest_metrics_json,
                latest_rates_json, ipv4, ipv6, ipv4_error, ipv6_error,
                traffic_quota_bytes, traffic_reset_day, traffic_mode,
                purchase_price_scaled, renewal_price_scaled, currency, billing_cycle,
                purchased_at, expires_at, auto_renew, billing_notes
         FROM servers
         ORDER BY sort_order ASC, is_local DESC, name COLLATE NOCASE ASC",
    )?;
    let rows = stmt
        .query_map([], |r| {
            let si_s: Option<String> = r.get(15)?;
            let lm_s: Option<String> = r.get(16)?;
            let lr_s: Option<String> = r.get(17)?;
            Ok(ServerSummaryRow {
                id: r.get(0)?,
                name: r.get(1)?,
                region_code: r.get(2)?,
                region_label: r.get(3)?,
                group_name: r.get(4)?,
                provider: r.get(5)?,
                plan_name: r.get(6)?,
                notes: r.get(7)?,
                is_local: r.get::<_, i64>(8)? != 0,
                enabled: r.get::<_, i64>(9)? != 0,
                sort_order: r.get(10)?,
                revoked: r.get::<_, i64>(11)? != 0,
                registered: r.get::<_, i64>(12)? != 0,
                agent_version: r.get(13)?,
                last_seen_at: r.get(14)?,
                static_info: si_s.and_then(|s| serde_json::from_str(&s).ok()),
                latest_metrics: lm_s.and_then(|s| serde_json::from_str(&s).ok()),
                latest_rates: lr_s.and_then(|s| serde_json::from_str(&s).ok()),
                ipv4: r.get(18)?,
                ipv6: r.get(19)?,
                ipv4_error: r.get(20)?,
                ipv6_error: r.get(21)?,
                traffic_quota_bytes: r.get::<_, Option<i64>>(22)?.map(|v| v.max(0) as u64),
                traffic_reset_day: r.get::<_, i64>(23)?.clamp(1, 31) as u32,
                traffic_mode: r.get(24)?,
                purchase_price_scaled: r.get(25)?,
                renewal_price_scaled: r.get(26)?,
                currency: r.get(27)?,
                billing_cycle: r.get(28)?,
                purchased_at: r.get(29)?,
                expires_at: r.get(30)?,
                auto_renew: r.get::<_, i64>(31)? != 0,
                billing_notes: r.get(32)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

type CarrierMedians = (Option<i64>, HashMap<String, Option<f64>>);

fn load_latest_carrier_medians(
    conn: &Connection,
    server_id: &str,
) -> rusqlite::Result<CarrierMedians> {
    let latest_ts: Option<i64> = conn
        .query_row(
            "SELECT MAX(ts) FROM net_quality_samples WHERE server_id=?1",
            [server_id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let mut map: HashMap<String, Option<f64>> = HashMap::new();
    for c in ["telecom", "unicom", "mobile"] {
        map.insert(c.to_owned(), None);
    }
    let Some(ts) = latest_ts else {
        return Ok((None, map));
    };
    let window_start = ts - 300; // Same 15m round finishes within a few minutes.
    let mut stmt = conn.prepare(
        "SELECT carrier, median_ms FROM net_quality_samples
         WHERE server_id=?1 AND ts >= ?2 AND status='ok' AND median_ms IS NOT NULL",
    )?;
    let mut buckets: HashMap<String, Vec<f64>> = HashMap::new();
    let rows = stmt.query_map(params![server_id, window_start], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))
    })?;
    for row in rows {
        let (carrier, med) = row?;
        buckets.entry(carrier).or_default().push(med);
    }
    for (carrier, mut vals) in buckets {
        map.insert(carrier, median_f64(&mut vals));
    }
    Ok((Some(ts), map))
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

    let (rx, tx): (i64, i64) = conn.query_row(
        "SELECT COALESCE(SUM(rx_bytes),0), COALESCE(SUM(tx_bytes),0)
         FROM traffic_daily WHERE server_id=?1 AND day>=?2 AND day<=?3",
        params![server_id, &start_s, &end_s],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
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

pub(crate) async fn get_overview(db: &ProbeDb, tz: Tz) -> Result<Value, String> {
    let now = unix_now_secs();
    db.call("query probe overview", move |conn| {
        let cfg = load_agent_config(conn)?;
        let rows = load_server_rows(conn)?;
        let mut online_count = 0usize;
        let mut offline_count = 0usize;
        let mut groups = std::collections::BTreeSet::new();
        let mut cards = Vec::with_capacity(rows.len());

        for r in rows {
            if !r.group_name.is_empty() {
                groups.insert(r.group_name.clone());
            }
            let online = !r.revoked && is_online(r.last_seen_at, now, cfg.offline_timeout_secs);
            if online {
                online_count += 1;
            } else {
                offline_count += 1;
            }
            let (net_ts, medians) = load_latest_carrier_medians(conn, &r.id)?;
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
            let disk_total = r.latest_metrics.as_ref().and_then(|m| m.disk_total_bytes);

            cards.push(json!({
                "id": r.id,
                "name": r.name,
                "region_code": r.region_code,
                "region_label": r.region_label,
                "group_name": r.group_name,
                "provider": r.provider,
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
                    "disk_used_pct": m.disk_used_pct,
                    "uptime_secs": m.uptime_secs,
                })),
                "rates": r.latest_rates,
                "traffic": traffic,
                "net_medians": {
                    "checked_at": net_ts,
                    "telecom": medians.get("telecom").copied().flatten(),
                    "unicom": medians.get("unicom").copied().flatten(),
                    "mobile": medians.get("mobile").copied().flatten(),
                },
                "sort_order": r.sort_order,
            }));
        }

        Ok(json!({
            "server_time": now,
            "time_zone": tz.name(),
            "offline_timeout_secs": cfg.offline_timeout_secs,
            "counts": {
                "total": online_count + offline_count,
                "online": online_count,
                "offline": offline_count,
            },
            "groups": groups.into_iter().collect::<Vec<_>>(),
            "servers": cards,
        }))
    })
    .await
}

pub(crate) async fn get_server_detail(
    db: &ProbeDb,
    server_id: &str,
    tz: Tz,
) -> Result<Option<Value>, String> {
    let sid = server_id.to_owned();
    let now = unix_now_secs();
    db.call("query probe server detail", move |conn| {
        let cfg = load_agent_config(conn)?;
        let rows = load_server_rows(conn)?;
        let Some(r) = rows.into_iter().find(|x| x.id == sid) else {
            return Ok(None);
        };
        let online = !r.revoked && is_online(r.last_seen_at, now, cfg.offline_timeout_secs);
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
             WHERE sc.server_id=?1
             ORDER BY sc.category, sc.service_id, sc.ip_version",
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

        // Current IP quality snapshots (IPv4 & IPv6 separate)
        let mut stmt_ip = conn.prepare(
            "SELECT ip_version, ip, kind, source, status, score, score_scale, risk_level, checked_at, payload_json, error
             FROM ip_quality_snapshots
             WHERE server_id=?1 AND is_current=1
             ORDER BY ip_version, source",
        )?;
        let ip_rows: Vec<Value> = stmt_ip
            .query_map([&r.id], |row| {
                let p_str: String = row.get(9)?;
                Ok(json!({
                    "ip_version": row.get::<_, i64>(0)?,
                    "ip": row.get::<_, String>(1)?,
                    "kind": row.get::<_, String>(2)?,
                    "source": row.get::<_, String>(3)?,
                    "status": row.get::<_, String>(4)?,
                    "score": row.get::<_, Option<i64>>(5)?,
                    "score_scale": row.get::<_, Option<String>>(6)?,
                    "risk_level": row.get::<_, Option<String>>(7)?,
                    "checked_at": row.get::<_, i64>(8)?,
                    "payload": serde_json::from_str::<Value>(&p_str).unwrap_or_else(|_| json!({})),
                    "error": row.get::<_, Option<String>>(10)?,
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        // IP history changes (distinct IP observations)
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

        // Recent speedtest runs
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

        // Active / pending tasks
        let mut stmt_tasks = conn.prepare(
            "SELECT task_id, task_json, state, message, created_at, updated_at
             FROM probe_tasks WHERE server_id=?1 ORDER BY created_at DESC LIMIT 15",
        )?;
        let tasks: Vec<Value> = stmt_tasks
            .query_map([&r.id], |row| {
                let tj: String = row.get(1)?;
                Ok(json!({
                    "task_id": row.get::<_, String>(0)?,
                    "task": serde_json::from_str::<Value>(&tj).unwrap_or_else(|_| json!({})),
                    "state": row.get::<_, String>(2)?,
                    "message": row.get::<_, Option<String>>(3)?,
                    "created_at": row.get::<_, i64>(4)?,
                    "updated_at": row.get::<_, i64>(5)?,
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let (net_ts, medians) = load_latest_carrier_medians(conn, &r.id)?;
        let rem_days = remaining_days(r.expires_at.as_deref(), now, tz);

        Ok(Some(json!({
            "server_time": now,
            "time_zone": tz.name(),
            "server": {
                "id": r.id,
                "name": r.name,
                "region_code": r.region_code,
                "region_label": r.region_label,
                "group_name": r.group_name,
                "provider": r.provider,
                "plan_name": r.plan_name,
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
                    "purchase_price": r.purchase_price_scaled.map(format_price_scaled),
                    "renewal_price": r.renewal_price_scaled.map(format_price_scaled),
                    "currency": r.currency,
                    "cycle": r.billing_cycle,
                    "purchased_at": r.purchased_at,
                    "expires_at": r.expires_at,
                    "remaining_days": rem_days,
                    "auto_renew": r.auto_renew,
                    "notes": r.billing_notes,
                },
            },
            "static_info": r.static_info,
            "latest_metrics": r.latest_metrics,
            "latest_rates": r.latest_rates,
            "net_medians": {
                "checked_at": net_ts,
                "telecom": medians.get("telecom").copied().flatten(),
                "unicom": medians.get("unicom").copied().flatten(),
                "mobile": medians.get("mobile").copied().flatten(),
            },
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

pub(crate) async fn get_metrics_series(
    db: &ProbeDb,
    server_id: &str,
    range: &str,
) -> Result<Value, String> {
    let sid = server_id.to_owned();
    let range_owned = range.to_owned();
    let now = unix_now_secs();
    db.call("query metrics series", move |conn| {
        let (table, since, ts_col, cpu_col, mem_col, swap_col, disk_col, load_col, rx_col, tx_col, resolution) =
            match range_owned.as_str() {
                "7d" => (
                    "metrics_15m",
                    now - 7 * 86_400,
                    "bucket_ts",
                    "cpu_avg",
                    "mem_avg",
                    "swap_avg",
                    "disk_avg",
                    "load1_avg",
                    "rx_bps_avg",
                    "tx_bps_avg",
                    "15m",
                ),
                "30d" => (
                    "metrics_1h",
                    now - 30 * 86_400,
                    "bucket_ts",
                    "cpu_avg",
                    "mem_avg",
                    "swap_avg",
                    "disk_avg",
                    "load1_avg",
                    "rx_bps_avg",
                    "tx_bps_avg",
                    "1h",
                ),
                _ => (
                    "metrics_raw",
                    now - 86_400,
                    "ts",
                    "cpu_pct",
                    "mem_used_pct",
                    "swap_used_pct",
                    "disk_used_pct",
                    "load1",
                    "rx_bps",
                    "tx_bps",
                    "2m",
                ),
            };

        let sql = format!(
            "SELECT {ts_col}, {cpu_col}, {mem_col}, {swap_col}, {disk_col}, {load_col}, {rx_col}, {tx_col}
             FROM {table} WHERE server_id=?1 AND {ts_col}>=?2 ORDER BY {ts_col} ASC LIMIT 1000"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut points: Vec<Value> = stmt
            .query_map(params![&sid, since], |r| {
                Ok(json!({
                    "ts": r.get::<_, i64>(0)?,
                    "cpu_pct": r.get::<_, f64>(1)?,
                    "mem_used_pct": r.get::<_, f64>(2)?,
                    "swap_used_pct": r.get::<_, f64>(3)?,
                    "disk_used_pct": r.get::<_, Option<f64>>(4)?,
                    "load1": r.get::<_, f64>(5)?,
                    "rx_bps": r.get::<_, Option<f64>>(6)?,
                    "tx_bps": r.get::<_, Option<f64>>(7)?,
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        // Fallback to raw samples if 15m/1h rollups haven't run yet for newly recorded servers.
        let mut effective_res = resolution;
        if points.is_empty() && table != "metrics_raw" {
            let mut stmt_fb = conn.prepare(
                "SELECT ts, cpu_pct, mem_used_pct, swap_used_pct, disk_used_pct, load1, rx_bps, tx_bps
                 FROM metrics_raw WHERE server_id=?1 AND ts>=?2 ORDER BY ts ASC LIMIT 1000",
            )?;
            points = stmt_fb
                .query_map(params![&sid, since], |r| {
                    Ok(json!({
                        "ts": r.get::<_, i64>(0)?,
                        "cpu_pct": r.get::<_, f64>(1)?,
                        "mem_used_pct": r.get::<_, f64>(2)?,
                        "swap_used_pct": r.get::<_, f64>(3)?,
                        "disk_used_pct": r.get::<_, Option<f64>>(4)?,
                        "load1": r.get::<_, f64>(5)?,
                        "rx_bps": r.get::<_, Option<f64>>(6)?,
                        "tx_bps": r.get::<_, Option<f64>>(7)?,
                    }))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            effective_res = "2m";
        }

        Ok(json!({
            "server_id": sid,
            "range": range_owned,
            "resolution": effective_res,
            "points": points,
        }))
    })
    .await
}

pub(crate) async fn get_net_quality(
    db: &ProbeDb,
    server_id: &str,
    range: &str,
    tz: Tz,
) -> Result<Value, String> {
    let sid = server_id.to_owned();
    let range_owned = range.to_owned();
    let now = unix_now_secs();
    db.call("query net quality series", move |conn| {
        let secs = match range_owned.as_str() {
            "7d" => 7 * 86_400,
            "30d" => 30 * 86_400,
            _ => 86_400,
        };
        let since = now - secs;

        let mut stmt = conn.prepare(
            "SELECT ts, target_id, carrier, region, ip_version, method, status,
                    sent, received, loss_pct, min_ms, avg_ms, median_ms, p95_ms, max_ms, jitter_ms, error
             FROM net_quality_samples
             WHERE server_id=?1 AND ts>=?2
             ORDER BY ts ASC LIMIT 3000",
        )?;
        let rows = stmt
            .query_map(params![&sid, since], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, i64>(7)?,
                    r.get::<_, i64>(8)?,
                    r.get::<_, f64>(9)?,
                    r.get::<_, Option<f64>>(10)?,
                    r.get::<_, Option<f64>>(11)?,
                    r.get::<_, Option<f64>>(12)?,
                    r.get::<_, Option<f64>>(13)?,
                    r.get::<_, Option<f64>>(14)?,
                    r.get::<_, Option<f64>>(15)?,
                    r.get::<_, Option<String>>(16)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let mut latest_by_target: BTreeMap<String, Value> = BTreeMap::new();
        let mut series_by_carrier: BTreeMap<String, Vec<Value>> = BTreeMap::new();
        let mut peak_vals: HashMap<String, Vec<f64>> = HashMap::new();
        let mut offpeak_vals: HashMap<String, Vec<f64>> = HashMap::new();
        let mut peak_loss: HashMap<String, Vec<f64>> = HashMap::new();
        let mut offpeak_loss: HashMap<String, Vec<f64>> = HashMap::new();

        for (ts, target_id, carrier, region, ip_v, method, status, sent, recv, loss, min_ms, avg_ms, med_ms, p95_ms, max_ms, jitter_ms, error) in rows {
            let item = json!({
                "ts": ts,
                "target_id": target_id,
                "carrier": carrier,
                "region": region,
                "ip_version": ip_v,
                "method": method,
                "status": status,
                "sent": sent,
                "received": recv,
                "loss_pct": loss,
                "min_ms": min_ms,
                "avg_ms": avg_ms,
                "median_ms": med_ms,
                "p95_ms": p95_ms,
                "max_ms": max_ms,
                "jitter_ms": jitter_ms,
                "error": error,
            });
            latest_by_target.insert(target_id.clone(), item.clone());

            // Evening peak: 20:00–24:00 in Asia/Shanghai (China mainland user evening peak).
            let cst_hour = DateTime::from_timestamp(ts, 0)
                .map(|dt| dt.with_timezone(&chrono_tz::Asia::Shanghai).hour())
                .unwrap_or(0);
            let is_peak = (20..24).contains(&cst_hour);
            if status == "ok"
                && let Some(m) = med_ms {
                    if is_peak {
                        peak_vals.entry(carrier.clone()).or_default().push(m);
                    } else {
                        offpeak_vals.entry(carrier.clone()).or_default().push(m);
                    }
                }
            if is_peak {
                peak_loss.entry(carrier.clone()).or_default().push(loss);
            } else {
                offpeak_loss.entry(carrier.clone()).or_default().push(loss);
            }

            series_by_carrier.entry(carrier).or_default().push(json!({
                "ts": ts,
                "target_id": target_id,
                "region": region,
                "status": status,
                "median_ms": med_ms,
                "loss_pct": loss,
                "jitter_ms": jitter_ms,
            }));
        }

        let avg = |v: &Vec<f64>| -> Option<f64> {
            if v.is_empty() {
                None
            } else {
                Some(round2(v.iter().sum::<f64>() / v.len() as f64))
            }
        };

        let mut peak_comparison = Vec::new();
        for carrier in ["telecom", "unicom", "mobile"] {
            let mut pk = peak_vals.remove(carrier).unwrap_or_default();
            let mut off = offpeak_vals.remove(carrier).unwrap_or_default();
            let pl = peak_loss.remove(carrier).unwrap_or_default();
            let ol = offpeak_loss.remove(carrier).unwrap_or_default();
            peak_comparison.push(json!({
                "carrier": carrier,
                "peak_median_ms": median_f64(&mut pk),
                "peak_loss_pct": avg(&pl),
                "peak_samples": pl.len(),
                "offpeak_median_ms": median_f64(&mut off),
                "offpeak_loss_pct": avg(&ol),
                "offpeak_samples": ol.len(),
            }));
        }

        Ok(json!({
            "server_id": sid,
            "range": range_owned,
            "time_zone": tz.name(),
            "methodology": "测量由 VPS 主动发起（非国内观察节点单向回测），采用非 root TCPing 端口连接探测。",
            "targets_catalog": NET_TARGETS.iter().map(|t| json!({
                "id": t.id, "label": t.label, "carrier": t.carrier, "region": t.region, "ip_version": t.ip_version
            })).collect::<Vec<_>>(),
            "latest": latest_by_target.into_values().collect::<Vec<_>>(),
            "peak_comparison": peak_comparison,
            "series": series_by_carrier,
        }))
    })
    .await
}

pub(crate) async fn get_compare(db: &ProbeDb, ids: &[String], tz: Tz) -> Result<Value, String> {
    let id_set: std::collections::BTreeSet<String> = ids.iter().cloned().collect();
    let now = unix_now_secs();
    db.call("query compare", move |conn| {
        let cfg = load_agent_config(conn)?;
        let rows = load_server_rows(conn)?;
        let mut items = Vec::new();
        for r in rows {
            if !id_set.is_empty() && !id_set.contains(&r.id) {
                continue;
            }
            let online = !r.revoked && is_online(r.last_seen_at, now, cfg.offline_timeout_secs);
            let (_, medians) = load_latest_carrier_medians(conn, &r.id)?;
            let traffic = cycle_traffic_stats(
                conn,
                &r.id,
                r.traffic_reset_day,
                &r.traffic_mode,
                r.traffic_quota_bytes,
                now,
                tz,
            )?;

            // Avg loss per carrier over last 24h
            let mut stmt_loss = conn.prepare(
                "SELECT carrier, ROUND(AVG(loss_pct), 2) FROM net_quality_samples
                 WHERE server_id=?1 AND ts>=?2 GROUP BY carrier",
            )?;
            let mut losses: HashMap<String, f64> = HashMap::new();
            for row in stmt_loss.query_map(params![&r.id, now - 86_400], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, f64>(1)?))
            })? {
                let (c, l) = row?;
                losses.insert(c, l);
            }

            // Latest IP risk scores (separate per database, never averaged)
            let mut stmt_ip = conn.prepare(
                "SELECT ip_version, source, status, score, risk_level, payload_json
                 FROM ip_quality_snapshots WHERE server_id=?1 AND is_current=1 AND kind='risk'",
            )?;
            let ip_risks: Vec<Value> = stmt_ip
                .query_map([&r.id], |row| {
                    let pj: String = row.get(5)?;
                    Ok(json!({
                        "ip_version": row.get::<_, i64>(0)?,
                        "source": row.get::<_, String>(1)?,
                        "status": row.get::<_, String>(2)?,
                        "score": row.get::<_, Option<i64>>(3)?,
                        "risk_level": row.get::<_, Option<String>>(4)?,
                        "is_datacenter": serde_json::from_str::<Value>(&pj).ok().and_then(|v| v["is_datacenter"].as_bool()),
                        "is_residential": serde_json::from_str::<Value>(&pj).ok().and_then(|v| v["is_residential"].as_bool()),
                    }))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;

            // Key service statuses (latest IPv4 preferred, otherwise IPv6)
            let mut stmt_svc = conn.prepare(
                "SELECT service_id, ip_version, status, region FROM service_checks
                 WHERE server_id=?1 ORDER BY checked_at DESC LIMIT 200",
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
                "provider": r.provider,
                "online": online,
                "specs": {
                    "cpu_cores": r.static_info.as_ref().map(|s| s.cpu_cores),
                    "mem_total_bytes": r.latest_metrics.as_ref().map(|m| m.mem_total_bytes),
                    "disk_total_bytes": r.latest_metrics.as_ref().and_then(|m| m.disk_total_bytes),
                },
                "metrics": r.latest_metrics.as_ref().map(|m| json!({
                    "cpu_pct": m.cpu_pct,
                    "mem_used_pct": m.mem_used_pct,
                    "disk_used_pct": m.disk_used_pct,
                })),
                "net": {
                    "telecom_ms": medians.get("telecom").copied().flatten(),
                    "telecom_loss": losses.get("telecom").copied(),
                    "unicom_ms": medians.get("unicom").copied().flatten(),
                    "unicom_loss": losses.get("unicom").copied(),
                    "mobile_ms": medians.get("mobile").copied().flatten(),
                    "mobile_loss": losses.get("mobile").copied(),
                },
                "traffic": traffic,
                "ip_risks": ip_risks,
                "services": svc_map.into_values().collect::<Vec<_>>(),
                "billing": {
                    "renewal_price": r.renewal_price_scaled.map(format_price_scaled),
                    "purchase_price": r.purchase_price_scaled.map(format_price_scaled),
                    "currency": r.currency,
                    "cycle": r.billing_cycle,
                    "expires_at": r.expires_at,
                    "remaining_days": remaining_days(r.expires_at.as_deref(), now, tz),
                },
            }));
        }
        Ok(json!({ "servers": items }))
    })
    .await
}

pub(crate) async fn get_billing(db: &ProbeDb, tz: Tz) -> Result<Value, String> {
    let now = unix_now_secs();
    db.call("query probe billing", move |conn| {
        let rows = load_server_rows(conn)?;
        let records: Vec<ServerBillingRecord> = rows
            .iter()
            .map(|r| ServerBillingRecord {
                provider: r.provider.clone(),
                region_label: r.region_label.clone(),
                purchase_price_scaled: r.purchase_price_scaled,
                renewal_price_scaled: r.renewal_price_scaled,
                currency: r.currency.clone(),
                cycle: r.billing_cycle.as_deref().and_then(BillingCycle::from_str),
            })
            .collect();
        let summary = summarize_billing(&records);
        let servers: Vec<Value> = rows
            .into_iter()
            .map(|r| {
                let rem = remaining_days(r.expires_at.as_deref(), now, tz);
                json!({
                    "id": r.id,
                    "name": r.name,
                    "region_code": r.region_code,
                    "region_label": r.region_label,
                    "provider": r.provider,
                    "plan_name": r.plan_name,
                    "purchase_price": r.purchase_price_scaled.map(format_price_scaled),
                    "renewal_price": r.renewal_price_scaled.map(format_price_scaled),
                    "currency": r.currency,
                    "cycle": r.billing_cycle,
                    "purchased_at": r.purchased_at,
                    "expires_at": r.expires_at,
                    "remaining_days": rem,
                    "auto_renew": r.auto_renew,
                    "notes": r.billing_notes,
                })
            })
            .collect();
        Ok(json!({
            "time_zone": tz.name(),
            "disclaimer": "费用数据仅用于展示与统计，不自动续费，不自动生成记账流水。",
            "summary": summary,
            "servers": servers,
        }))
    })
    .await
}

pub(crate) async fn get_settings(db: &ProbeDb) -> Result<Value, String> {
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
