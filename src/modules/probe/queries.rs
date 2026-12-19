//! Fast read queries for overview cards, detail tabs, time-series charts, comparison, and billing.

use super::{
    billing::{
        BillingCycle, ServerBillingRecord, format_price_scaled, remaining_days, summarize_billing,
    },
    ip_quality::IP_PROVIDERS,
    runtime::expire_stale_tasks,
    secrets::ProbeSecrets,
    storage::{ProbeDb, load_agent_config},
    traffic::{IntervalRates, compute_billed_bytes, current_billing_cycle, date_in_tz},
};
use chrono::{DateTime, Duration as ChronoDuration, Timelike};
use chrono_tz::Tz;
use probe_core::{
    DiskSample, ResourceMetrics, StaticInfo, net_quality::NET_TARGETS, services::SERVICES,
    sysinfo::round2, unix_now_secs,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

fn is_measurable_net_status(status: &str) -> bool {
    matches!(status, "ok" | "timeout")
}

/// Sample-count-weighted median. Reduces to the exact standard median when all weights are equal.
fn weighted_median(pairs: &mut [(f64, u64)]) -> Option<f64> {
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

async fn probe_key_health(
    db: &ProbeDb,
    secrets: Option<&ProbeSecrets>,
    key_error: Option<&'static str>,
) -> Value {
    let mut undecryptable = 0usize;
    if let Some(s) = secrets {
        let rows: Vec<(String, String)> = db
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
        for (prov, enc) in rows {
            if s.open(&prov, &enc).is_err() {
                undecryptable += 1;
            }
        }
    }
    json!({
        "db_ok": true,
        "key_ok": secrets.is_some() && undecryptable == 0,
        "key_error": key_error,
        "undecryptable_keys": undecryptable,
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
    latest_disk: Option<DiskSample>,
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
                latest_rates_json, latest_disk_json, ipv4, ipv6, ipv4_error, ipv6_error,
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
            let ld_s: Option<String> = r.get(18)?;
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
                latest_disk: ld_s.and_then(|s| serde_json::from_str(&s).ok()),
                ipv4: r.get(19)?,
                ipv6: r.get(20)?,
                ipv4_error: r.get(21)?,
                ipv6_error: r.get(22)?,
                traffic_quota_bytes: r.get::<_, Option<i64>>(23)?.map(|v| v.max(0) as u64),
                traffic_reset_day: r.get::<_, i64>(24)?.clamp(1, 31) as u32,
                traffic_mode: r.get(25)?,
                purchase_price_scaled: r.get(26)?,
                renewal_price_scaled: r.get(27)?,
                currency: r.get(28)?,
                billing_cycle: r.get(29)?,
                purchased_at: r.get(30)?,
                expires_at: r.get(31)?,
                auto_renew: r.get::<_, i64>(32)? != 0,
                billing_notes: r.get(33)?,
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
    // Match exact latest round timestamp so manual checks never mix with earlier rounds.
    let mut stmt = conn.prepare(
        "SELECT carrier, median_ms, received FROM net_quality_samples
         WHERE server_id=?1 AND ts = ?2 AND status='ok' AND median_ms IS NOT NULL AND received > 0",
    )?;
    let mut buckets: HashMap<String, Vec<(f64, u64)>> = HashMap::new();
    let rows = stmt.query_map(params![server_id, ts], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, f64>(1)?,
            r.get::<_, i64>(2)?.max(0) as u64,
        ))
    })?;
    for row in rows {
        let (carrier, med, recv) = row?;
        buckets.entry(carrier).or_default().push((med, recv));
    }
    for (carrier, mut vals) in buckets {
        map.insert(carrier, weighted_median(&mut vals));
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

pub(crate) async fn get_overview(
    db: &ProbeDb,
    tz: Tz,
    secrets: Option<&ProbeSecrets>,
    key_error: Option<&'static str>,
) -> Result<Value, String> {
    let now = unix_now_secs();
    let health = probe_key_health(db, secrets, key_error).await;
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
                    "disk_used_pct": m.disk_used_pct.or_else(|| r.latest_disk.as_ref().map(|d| d.disk_used_pct)),
                    "uptime_secs": m.uptime_secs,
                })),
                "latest_disk": r.latest_disk,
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
            "health": health,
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

        // Expire stale pending/dispatched/running tasks before surfacing them in detail view.
        let _ = expire_stale_tasks(conn, now)?;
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
            "latest_disk": r.latest_disk,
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

fn query_metrics_series_sync(
    conn: &Connection,
    server_id: &str,
    range: &str,
    now: i64,
) -> rusqlite::Result<Value> {
    let row_to_json = |r: &rusqlite::Row<'_>| -> rusqlite::Result<Value> {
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
    };

    let (points, effective_res) = match range {
        "7d" | "30d" => {
            let (table, since, bucket_secs, res_label) = if range == "7d" {
                ("metrics_15m", now - 7 * 86_400, 900i64, "15m")
            } else {
                ("metrics_1h", now - 30 * 86_400, 3600i64, "1h")
            };
            let sql = format!(
                "SELECT bucket_ts, cpu_avg, mem_avg, swap_avg, disk_avg, load1_avg, rx_bps_avg, tx_bps_avg, samples
                 FROM {table} WHERE server_id=?1 AND bucket_ts>=?2 ORDER BY bucket_ts ASC"
            );
            let mut merged: BTreeMap<i64, (i64, Value)> = BTreeMap::new();
            let mut stmt = conn.prepare(&sql)?;
            for row in stmt.query_map(params![server_id, since], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(8)?, row_to_json(r)?))
            })? {
                let (bts, samples, val) = row?;
                merged.insert(bts, (samples, val));
            }
            // Recompute every bucket covered by metrics_raw (aligned from bucket start) so
            // newly appended samples inside the latest already-rolled-up bucket are never lost
            // or double-counted. Keep historical rollup buckets when raw rows were pruned.
            let raw_since = (since / bucket_secs) * bucket_secs;
            let mut stmt_raw = conn.prepare(
                "SELECT (ts / ?3) * ?3 AS bts,
                        ROUND(AVG(cpu_pct), 2),
                        ROUND(AVG(mem_used_pct), 2),
                        ROUND(AVG(swap_used_pct), 2),
                        ROUND(AVG(disk_used_pct), 2),
                        ROUND(AVG(load1), 2),
                        ROUND(AVG(rx_bps), 2),
                        ROUND(AVG(tx_bps), 2),
                        COUNT(*)
                 FROM metrics_raw
                 WHERE server_id=?1 AND ts>=?2
                 GROUP BY bts
                 HAVING bts >= ?4
                 ORDER BY bts ASC",
            )?;
            for row in stmt_raw
                .query_map(params![server_id, raw_since, bucket_secs, since], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(8)?, row_to_json(r)?))
                })?
            {
                let (bts, raw_samples, val) = row?;
                match merged.get(&bts) {
                    Some((rollup_samples, _)) if raw_samples < *rollup_samples => {}
                    _ => {
                        merged.insert(bts, (raw_samples, val));
                    }
                }
            }
            let pts: Vec<Value> = merged.into_values().map(|(_, v)| v).collect();
            (pts, res_label)
        }
        _ => {
            let since = now - 86_400;
            let raw_count: i64 = conn.query_row(
                "SELECT COUNT(*) FROM metrics_raw WHERE server_id=?1 AND ts>=?2",
                params![server_id, since],
                |r| r.get(0),
            )?;
            if raw_count <= 720 {
                let mut stmt = conn.prepare(
                    "SELECT ts, cpu_pct, mem_used_pct, swap_used_pct, disk_used_pct, load1, rx_bps, tx_bps
                     FROM metrics_raw WHERE server_id=?1 AND ts>=?2 ORDER BY ts ASC",
                )?;
                let pts = stmt
                    .query_map(params![server_id, since], row_to_json)?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                (pts, "2m")
            } else {
                // Aggregate full 24h window into 2-minute buckets (<= 720 points, never drops latest rows).
                let mut stmt = conn.prepare(
                    "SELECT (ts / 120) * 120 AS bts,
                            ROUND(AVG(cpu_pct), 2),
                            ROUND(AVG(mem_used_pct), 2),
                            ROUND(AVG(swap_used_pct), 2),
                            ROUND(AVG(disk_used_pct), 2),
                            ROUND(AVG(load1), 2),
                            ROUND(AVG(rx_bps), 2),
                            ROUND(AVG(tx_bps), 2)
                     FROM metrics_raw
                     WHERE server_id=?1 AND ts>=?2
                     GROUP BY bts
                     ORDER BY bts ASC",
                )?;
                let pts = stmt
                    .query_map(params![server_id, since], row_to_json)?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                (pts, "2m (聚合)")
            }
        }
    };

    Ok(json!({
        "server_id": server_id,
        "range": range,
        "resolution": effective_res,
        "points": points,
    }))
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
        query_metrics_series_sync(conn, &sid, &range_owned, now)
    })
    .await
}

#[derive(Default)]
struct NetBucketAcc {
    latest_ts: i64,
    latencies: Vec<(f64, u64)>,
    jitters: Vec<(f64, u64)>,
    measurable_sent: u64,
    measurable_recv: u64,
    measurable_samples: usize,
    ok_samples: usize,
    unmeasurable_samples: usize,
}

#[derive(Default)]
struct PeakAcc {
    latencies: Vec<(f64, u64)>,
    measurable_sent: u64,
    measurable_recv: u64,
    measurable_samples: usize,
    unmeasurable_samples: usize,
}

fn tcp_fail_rate(sent: u64, recv: u64) -> Option<f64> {
    if sent == 0 {
        return None;
    }
    Some(round2((sent.saturating_sub(recv) as f64 / sent as f64) * 100.0).clamp(0.0, 100.0))
}

fn query_net_quality_sync(
    conn: &Connection,
    server_id: &str,
    range: &str,
    tz: Tz,
    now: i64,
) -> rusqlite::Result<Value> {
    let (secs, bucket_secs) = match range {
        "7d" => (7 * 86_400i64, 3600i64),
        "30d" => (30 * 86_400i64, 14_400i64),
        _ => (86_400i64, 300i64),
    };
    let since = now - secs;

    // Load the exact latest measurement round separately so it is never truncated or mixed across rounds.
    let latest_ts: Option<i64> = conn
        .query_row(
            "SELECT MAX(ts) FROM net_quality_samples WHERE server_id=?1",
            [server_id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let mut latest = Vec::new();
    if let Some(lts) = latest_ts {
        let mut stmt_lat = conn.prepare(
            "SELECT ts, target_id, carrier, region, ip_version, method, status,
                    sent, received, loss_pct, min_ms, avg_ms, median_ms, p95_ms, max_ms, jitter_ms, error
             FROM net_quality_samples
             WHERE server_id=?1 AND ts=?2
             ORDER BY carrier, region, ip_version",
        )?;
        latest = stmt_lat
            .query_map(params![server_id, lts], |r| {
                let status: String = r.get(6)?;
                let measurable = is_measurable_net_status(&status);
                let loss_pct: Option<f64> = if measurable { Some(r.get(9)?) } else { None };
                Ok(json!({
                    "ts": r.get::<_, i64>(0)?,
                    "target_id": r.get::<_, String>(1)?,
                    "carrier": r.get::<_, String>(2)?,
                    "region": r.get::<_, String>(3)?,
                    "ip_version": r.get::<_, i64>(4)?,
                    "method": r.get::<_, String>(5)?,
                    "status": status,
                    "sent": r.get::<_, i64>(7)?,
                    "received": r.get::<_, i64>(8)?,
                    "loss_pct": loss_pct,
                    "fail_rate_pct": loss_pct,
                    "min_ms": r.get::<_, Option<f64>>(10)?,
                    "avg_ms": r.get::<_, Option<f64>>(11)?,
                    "median_ms": r.get::<_, Option<f64>>(12)?,
                    "p95_ms": r.get::<_, Option<f64>>(13)?,
                    "max_ms": r.get::<_, Option<f64>>(14)?,
                    "jitter_ms": r.get::<_, Option<f64>>(15)?,
                    "error": r.get::<_, Option<String>>(16)?,
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
    }

    // Stream ALL rows in [since, now] with zero LIMIT truncation into bounded time buckets
    // and full-range peak/off-peak accumulators.
    let mut stmt = conn.prepare(
        "SELECT ts, carrier, status, sent, received, median_ms, jitter_ms
         FROM net_quality_samples
         WHERE server_id=?1 AND ts>?2 AND ts<=?3
         ORDER BY ts ASC",
    )?;
    let mut buckets: BTreeMap<(String, i64), NetBucketAcc> = BTreeMap::new();
    let mut peak_map: HashMap<String, PeakAcc> = HashMap::new();
    let mut offpeak_map: HashMap<String, PeakAcc> = HashMap::new();
    let mut total_samples = 0usize;

    let mut rows = stmt.query(params![server_id, since, now])?;
    while let Some(r) = rows.next()? {
        total_samples += 1;
        let ts: i64 = r.get(0)?;
        let carrier: String = r.get(1)?;
        let status: String = r.get(2)?;
        let sent = r.get::<_, i64>(3)?.max(0) as u64;
        let recv = r.get::<_, i64>(4)?.max(0) as u64;
        let med_ms: Option<f64> = r.get(5)?;
        let jitter_ms: Option<f64> = r.get(6)?;

        let bucket_ts = (ts / bucket_secs) * bucket_secs;
        let b = buckets.entry((carrier.clone(), bucket_ts)).or_default();
        b.latest_ts = b.latest_ts.max(ts);

        // Evening peak: 20:00–24:00 in Asia/Shanghai (China mainland evening peak).
        let cst_hour = DateTime::from_timestamp(ts, 0)
            .map(|dt| dt.with_timezone(&chrono_tz::Asia::Shanghai).hour())
            .unwrap_or(0);
        let p = if (20..24).contains(&cst_hour) {
            peak_map.entry(carrier).or_default()
        } else {
            offpeak_map.entry(carrier).or_default()
        };

        if is_measurable_net_status(&status) && sent > 0 {
            b.measurable_samples += 1;
            b.measurable_sent = b.measurable_sent.saturating_add(sent);
            b.measurable_recv = b.measurable_recv.saturating_add(recv);
            p.measurable_samples += 1;
            p.measurable_sent = p.measurable_sent.saturating_add(sent);
            p.measurable_recv = p.measurable_recv.saturating_add(recv);
            if status == "ok" && recv > 0 {
                b.ok_samples += 1;
                if let Some(m) = med_ms {
                    b.latencies.push((m, recv));
                    p.latencies.push((m, recv));
                }
                if let Some(j) = jitter_ms {
                    b.jitters.push((j, recv));
                }
            }
        } else {
            b.unmeasurable_samples += 1;
            p.unmeasurable_samples += 1;
        }
    }

    let mut series_by_carrier: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for ((carrier, bucket_ts), mut b) in buckets {
        let med = weighted_median(&mut b.latencies);
        let jit = weighted_median(&mut b.jitters);
        let fail_rate = tcp_fail_rate(b.measurable_sent, b.measurable_recv);
        series_by_carrier.entry(carrier).or_default().push(json!({
            "ts": bucket_ts,
            "latest_ts": b.latest_ts,
            "median_ms": med,
            "jitter_ms": jit,
            "loss_pct": fail_rate,
            "fail_rate_pct": fail_rate,
            "ok_samples": b.ok_samples,
            "measurable_samples": b.measurable_samples,
            "unmeasurable_samples": b.unmeasurable_samples,
            "sent": b.measurable_sent,
            "received": b.measurable_recv,
        }));
    }

    let mut peak_comparison = Vec::new();
    for carrier in ["telecom", "unicom", "mobile"] {
        let mut pk = peak_map.remove(carrier).unwrap_or_default();
        let mut off = offpeak_map.remove(carrier).unwrap_or_default();
        let pk_fail = tcp_fail_rate(pk.measurable_sent, pk.measurable_recv);
        let off_fail = tcp_fail_rate(off.measurable_sent, off.measurable_recv);
        peak_comparison.push(json!({
            "carrier": carrier,
            "peak_median_ms": weighted_median(&mut pk.latencies),
            "peak_loss_pct": pk_fail,
            "peak_fail_rate_pct": pk_fail,
            "peak_samples": pk.measurable_samples,
            "peak_unmeasurable_samples": pk.unmeasurable_samples,
            "offpeak_median_ms": weighted_median(&mut off.latencies),
            "offpeak_loss_pct": off_fail,
            "offpeak_fail_rate_pct": off_fail,
            "offpeak_samples": off.measurable_samples,
            "offpeak_unmeasurable_samples": off.unmeasurable_samples,
        }));
    }

    Ok(json!({
        "server_id": server_id,
        "range": range,
        "bucket_secs": bucket_secs,
        "total_samples": total_samples,
        "time_zone": tz.name(),
        "methodology": "测量方向：由目标 VPS 主动向中国大陆电信/联通/移动观测点发起（非国内观察节点单向回测）。检测方法：非 root TCPing（TCP 握手连接探测）；表中比例为按有效探测包加权的 TCP 连接失败率（不等同于 ICMP 真实网络丢包率），目标拒绝连接、协议/地址族不支持或连接异常样本不计入运营商均值。",
        "targets_catalog": NET_TARGETS.iter().map(|t| json!({
            "id": t.id, "label": t.label, "carrier": t.carrier, "region": t.region, "ip_version": t.ip_version
        })).collect::<Vec<_>>(),
        "latest": latest,
        "peak_comparison": peak_comparison,
        "series": series_by_carrier,
    }))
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
        query_net_quality_sync(conn, &sid, &range_owned, tz, now)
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

            // Sample-weighted TCP failure rate per carrier over last 24h (measurable ok/timeout only).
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
                    "disk_total_bytes": r.latest_disk.as_ref().map(|d| d.disk_total_bytes).or_else(|| r.latest_metrics.as_ref().and_then(|m| m.disk_total_bytes)),
                },
                "metrics": r.latest_metrics.as_ref().map(|m| json!({
                    "cpu_pct": m.cpu_pct,
                    "mem_used_pct": m.mem_used_pct,
                    "disk_used_pct": m.disk_used_pct.or_else(|| r.latest_disk.as_ref().map(|d| d.disk_used_pct)),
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

pub(crate) async fn get_settings(
    db: &ProbeDb,
    secrets: Option<&ProbeSecrets>,
    key_error: Option<&'static str>,
) -> Result<Value, String> {
    let db_bytes = std::fs::metadata(db.path()).map(|m| m.len()).unwrap_or(0);
    let health = probe_key_health(db, secrets, key_error).await;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn mem_db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE servers (id TEXT PRIMARY KEY);
             INSERT INTO servers VALUES ('s1');
             CREATE TABLE metrics_raw (
               server_id TEXT NOT NULL, ts INTEGER NOT NULL,
               cpu_pct REAL NOT NULL, cpu_steal_pct REAL NOT NULL,
               load1 REAL NOT NULL, load5 REAL NOT NULL, load15 REAL NOT NULL,
               mem_total_bytes INTEGER NOT NULL, mem_avail_bytes INTEGER NOT NULL,
               mem_used_bytes INTEGER NOT NULL, mem_used_pct REAL NOT NULL,
               swap_total_bytes INTEGER NOT NULL, swap_used_bytes INTEGER NOT NULL,
               swap_used_pct REAL NOT NULL,
               disk_total_bytes INTEGER, disk_used_bytes INTEGER,
               disk_avail_bytes INTEGER, disk_used_pct REAL,
               rx_bps REAL, tx_bps REAL, uptime_secs INTEGER NOT NULL,
               PRIMARY KEY (server_id, ts)
             );
             CREATE TABLE metrics_15m (
               server_id TEXT NOT NULL, bucket_ts INTEGER NOT NULL, samples INTEGER NOT NULL,
               cpu_avg REAL NOT NULL, cpu_max REAL NOT NULL, steal_avg REAL NOT NULL,
               mem_avg REAL NOT NULL, mem_max REAL NOT NULL, swap_avg REAL NOT NULL,
               disk_avg REAL, load1_avg REAL NOT NULL, rx_bps_avg REAL, tx_bps_avg REAL,
               PRIMARY KEY (server_id, bucket_ts)
             );
             CREATE TABLE metrics_1h (
               server_id TEXT NOT NULL, bucket_ts INTEGER NOT NULL, samples INTEGER NOT NULL,
               cpu_avg REAL NOT NULL, cpu_max REAL NOT NULL, steal_avg REAL NOT NULL,
               mem_avg REAL NOT NULL, mem_max REAL NOT NULL, swap_avg REAL NOT NULL,
               disk_avg REAL, load1_avg REAL NOT NULL, rx_bps_avg REAL, tx_bps_avg REAL,
               PRIMARY KEY (server_id, bucket_ts)
             );
             CREATE TABLE net_quality_samples (
               id INTEGER PRIMARY KEY AUTOINCREMENT, server_id TEXT NOT NULL, ts INTEGER NOT NULL,
               target_id TEXT NOT NULL, carrier TEXT NOT NULL, region TEXT NOT NULL,
               ip_version INTEGER NOT NULL, method TEXT NOT NULL, status TEXT NOT NULL,
               sent INTEGER NOT NULL, received INTEGER NOT NULL, loss_pct REAL NOT NULL,
               min_ms REAL, avg_ms REAL, median_ms REAL, p95_ms REAL, max_ms REAL,
               jitter_ms REAL, error TEXT
             );",
        )
        .unwrap();
        conn
    }

    #[test]
    fn net_quality_full_range_1d_7d_30d_has_zero_truncation_and_includes_latest() {
        let mut conn = mem_db();
        let now = 1_766_102_400i64; // Exact hour boundary
        let tx = conn.transaction().unwrap();
        // 30 days * 96 rounds/day * 9 targets = 25,920 rows (matches independent acceptance repro).
        for round in 0..(30 * 96) {
            let ts = now - (30 * 96 - 1 - round) * 900;
            for (tid, carrier) in [
                ("ct-bj", "telecom"),
                ("ct-sh", "telecom"),
                ("ct-gd", "telecom"),
                ("cu-bj", "unicom"),
                ("cu-sh", "unicom"),
                ("cu-gd", "unicom"),
                ("cm-bj", "mobile"),
                ("cm-sh", "mobile"),
                ("cm-gd", "mobile"),
            ] {
                tx.execute(
                    "INSERT INTO net_quality_samples(server_id, ts, target_id, carrier, region, ip_version, method, status, sent, received, loss_pct, median_ms, jitter_ms)
                     VALUES('s1', ?1, ?2, ?3, 'bj', 4, 'tcping', 'ok', 20, 20, 0.0, 35.0, 2.0)",
                    params![ts, tid, carrier],
                )
                .unwrap();
            }
        }
        tx.commit().unwrap();

        let q1 =
            query_net_quality_sync(&conn, "s1", "24h", chrono_tz::Asia::Hong_Kong, now).unwrap();
        assert_eq!(q1["total_samples"], 96 * 9);
        assert_eq!(q1["latest"].as_array().unwrap().len(), 9);
        assert_eq!(q1["latest"][0]["ts"], now);
        assert_eq!(
            q1["series"]["telecom"].as_array().unwrap().last().unwrap()["latest_ts"],
            now
        );

        let q7 =
            query_net_quality_sync(&conn, "s1", "7d", chrono_tz::Asia::Hong_Kong, now).unwrap();
        assert_eq!(q7["total_samples"], 7 * 96 * 9);
        assert!(q7["series"]["telecom"].as_array().unwrap().len() <= 170);
        assert_eq!(
            q7["series"]["telecom"].as_array().unwrap().last().unwrap()["latest_ts"],
            now
        );

        let q30 =
            query_net_quality_sync(&conn, "s1", "30d", chrono_tz::Asia::Hong_Kong, now).unwrap();
        assert_eq!(q30["total_samples"], 30 * 96 * 9);
        assert!(q30["series"]["telecom"].as_array().unwrap().len() <= 185);
        assert_eq!(
            q30["series"]["telecom"].as_array().unwrap().last().unwrap()["latest_ts"],
            now
        );
        let pk_ct = q30["peak_comparison"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["carrier"] == "telecom")
            .unwrap();
        assert_eq!(
            pk_ct["peak_samples"].as_u64().unwrap() + pk_ct["offpeak_samples"].as_u64().unwrap(),
            30 * 96 * 3
        );
    }

    #[test]
    fn metrics_series_aggregates_24h_above_720_and_appends_fresh_raw_tail() {
        let mut conn = mem_db();
        let now = 1_766_102_400i64;
        let tx = conn.transaction().unwrap();
        // 2,880 rows across 24h (30s interval)
        for i in 0..2880 {
            let ts = now - (2879 - i) * 30;
            let cpu = if i == 2879 { 99.0 } else { 20.0 };
            tx.execute(
                "INSERT INTO metrics_raw VALUES('s1', ?1, ?2, 0, 0.1, 0.1, 0.1, 1000, 500, 500, 50, 0, 0, 0, 1000, 200, 800, 20, 10, 10, 100)",
                params![ts, cpu],
            )
            .unwrap();
        }
        tx.execute(
            "INSERT INTO metrics_15m VALUES('s1', ?1, 6, 10, 10, 0, 50, 50, 0, 20, 0.1, 10, 10)",
            [now - 7200],
        )
        .unwrap();
        tx.commit().unwrap();

        let m24 = query_metrics_series_sync(&conn, "s1", "24h", now).unwrap();
        let pts = m24["points"].as_array().unwrap();
        assert!(pts.len() <= 721, "24h aggregated points must stay bounded");
        assert!(pts.last().unwrap()["ts"].as_i64().unwrap() >= now - 120);

        let m7 = query_metrics_series_sync(&conn, "s1", "7d", now).unwrap();
        let pts7 = m7["points"].as_array().unwrap();
        assert!(pts7.last().unwrap()["ts"].as_i64().unwrap() >= now - 900);
    }

    #[test]
    fn excludes_unmeasurable_targets_weights_samples_and_isolates_latest_round() {
        let conn = mem_db();
        let now = 1_766_102_400i64;
        // Older round (t = now - 100) must NOT mix with exact latest round (t = now).
        conn.execute(
            "INSERT INTO net_quality_samples(server_id, ts, target_id, carrier, region, ip_version, method, status, sent, received, loss_pct, median_ms)
             VALUES('s1', ?1, 'ct-sh', 'telecom', 'sh', 4, 'tcping', 'ok', 20, 20, 0.0, 200.0)",
            [now - 100],
        )
        .unwrap();
        // Latest round: telecom has 1 ok (18/20, med=40ms) + 1 refused (0/3, loss_pct=0) + 1 unsupported (0/2, loss_pct=0).
        conn.execute(
            "INSERT INTO net_quality_samples(server_id, ts, target_id, carrier, region, ip_version, method, status, sent, received, loss_pct, median_ms)
             VALUES('s1', ?1, 'ct-bj', 'telecom', 'bj', 4, 'tcping', 'ok', 20, 18, 10.0, 40.0)",
            [now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO net_quality_samples(server_id, ts, target_id, carrier, region, ip_version, method, status, sent, received, loss_pct, median_ms)
             VALUES('s1', ?1, 'ct-gd', 'telecom', 'gd', 4, 'tcping', 'refused', 3, 0, 0.0, NULL)",
            [now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO net_quality_samples(server_id, ts, target_id, carrier, region, ip_version, method, status, sent, received, loss_pct, median_ms)
             VALUES('s1', ?1, 'ct-bj-v6', 'telecom', 'bj', 6, 'tcping', 'unsupported', 2, 0, 0.0, NULL)",
            [now],
        )
        .unwrap();

        let (lts, medians) = load_latest_carrier_medians(&conn, "s1").unwrap();
        assert_eq!(lts, Some(now));
        assert_eq!(medians.get("telecom").copied().flatten(), Some(40.0));

        let mut pairs = vec![(10.0, 2u64), (100.0, 18u64)];
        assert_eq!(weighted_median(&mut pairs), Some(100.0));

        let q =
            query_net_quality_sync(&conn, "s1", "24h", chrono_tz::Asia::Hong_Kong, now).unwrap();
        let series_ct = q["series"]["telecom"].as_array().unwrap();
        let latest_bucket = series_ct.last().unwrap();
        // Measurable samples in latest bucket: 18/20 => 10.0% TCP failure rate (refused & unsupported excluded!).
        assert_eq!(latest_bucket["fail_rate_pct"], 10.0);
        assert_eq!(latest_bucket["unmeasurable_samples"], 2);
        let refused_row = q["latest"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["target_id"] == "ct-gd")
            .unwrap();
        assert!(refused_row["loss_pct"].is_null());
    }

    fn rollup_db() -> Connection {
        let conn = mem_db();
        conn.execute_batch(
            "CREATE TABLE net_quality_daily (
               server_id TEXT NOT NULL, day TEXT NOT NULL, carrier TEXT NOT NULL,
               region TEXT NOT NULL, ip_version INTEGER NOT NULL, samples INTEGER NOT NULL,
               ok_samples INTEGER NOT NULL, median_ms_avg REAL, loss_pct_avg REAL,
               jitter_ms_avg REAL, peak_median_ms_avg REAL, offpeak_median_ms_avg REAL,
               PRIMARY KEY (server_id, day, carrier, region, ip_version)
             );
             CREATE TABLE service_checks (
               id INTEGER PRIMARY KEY AUTOINCREMENT, server_id TEXT NOT NULL,
               service_id TEXT NOT NULL, category TEXT NOT NULL, ip_version INTEGER NOT NULL,
               status TEXT NOT NULL, region TEXT, http_status INTEGER, detail TEXT,
               checked_at INTEGER NOT NULL
             );
             CREATE TABLE agent_reports_dedup (
               server_id TEXT NOT NULL, report_id TEXT NOT NULL, received_at INTEGER NOT NULL,
               PRIMARY KEY (server_id, report_id)
             );
             CREATE TABLE probe_tasks (
               task_id TEXT PRIMARY KEY, server_id TEXT NOT NULL, task_json TEXT NOT NULL,
               state TEXT NOT NULL, message TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
             );",
        )
        .unwrap();

        conn
    }

    #[test]
    fn sparse_metrics_keep_their_averages_after_raw_retention() {
        let mut conn = rollup_db();
        let hour = 1_766_102_400i64;
        for (i, value) in [Some(10), None, Some(10), None, Some(70), None]
            .into_iter()
            .enumerate()
        {
            conn.execute(
                "INSERT INTO metrics_raw VALUES('s1', ?1, ?2, 0, 0.1, 0.1, 0.1, 1000, 500, 500, 50, 0, 0, 0, NULL, NULL, NULL, ?3, ?3, ?3, 100)",
                params![hour + i as i64 * 300, 10 + i as i64 * 2, value],
            )
            .unwrap();
        }
        // The preceding hour has no disk samples, a genuine zero RX and two TX samples.
        conn.execute(
            "INSERT INTO metrics_raw VALUES
             ('s1', ?1, 10, 0, 0, 0, 0, 1000, 500, 500, 50, 0, 0, 0, NULL, NULL, NULL, NULL, 0, 20, 100),
             ('s1', ?2, 10, 0, 0, 0, 0, 1000, 500, 500, 50, 0, 0, 0, NULL, NULL, NULL, NULL, NULL, 60, 400)",
            [hour - 600, hour - 300],
        )
        .unwrap();
        let before = query_metrics_series_sync(&conn, "s1", "30d", hour + 1800).unwrap();
        let points = before["points"].as_array().unwrap();
        assert_eq!(points.len(), 2);
        assert!(points[0]["disk_used_pct"].is_null());
        assert_eq!(points[0]["rx_bps"], 0.0);
        assert_eq!(points[0]["tx_bps"], 40.0);
        let point = &points[1];
        assert_eq!(point["cpu_pct"], 15.0);
        for key in ["disk_used_pct", "rx_bps", "tx_bps"] {
            assert_eq!(point[key], 30.0);
        }

        let after = hour + 8 * 86_400;
        let (_, pruned) = super::super::storage::rollup_and_prune(&mut conn, after).unwrap();
        assert_eq!(pruned, 8);
        let stored = query_metrics_series_sync(&conn, "s1", "30d", after).unwrap();
        assert_eq!(stored["points"], before["points"]);

        // A partial replay after raw retention must not replace the more complete hour.
        conn.execute(
            "INSERT INTO metrics_raw VALUES('s1', ?1, 99, 0, 0, 0, 0, 1000, 500, 500, 50, 0, 0, 0, NULL, NULL, NULL, NULL, NULL, NULL, 100)",
            [hour],
        )
        .unwrap();
        super::super::storage::rollup_and_prune(&mut conn, hour + 31 * 86_400).unwrap();
        let counts: (i64, i64, f64) = conn
            .query_row(
                "SELECT (SELECT COUNT(*) FROM metrics_15m), samples, disk_avg FROM metrics_1h WHERE bucket_ts=?1",
                [hour],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(counts, (0, 6, 30.0));
    }

    #[test]
    fn metrics_series_recomputes_partial_latest_rollup_bucket_for_7d_and_30d() {
        let mut conn = rollup_db();
        let bucket_1h = 1_766_102_400i64; // Exact 1h & 15m boundary
        let now = bucket_1h + 600;
        // Historical 1h bucket 10 days ago with NO raw rows (must remain preserved).
        let old_1h = bucket_1h - 10 * 86_400;
        conn.execute(
            "INSERT INTO metrics_1h VALUES('s1', ?1, 10, 22.5, 40.0, 0.0, 50.0, 55.0, 0.0, 30.0, 0.2, 100.0, 50.0)",
            [old_1h],
        )
        .unwrap();
        // First sample inside current 15m & 1h bucket: CPU = 10%
        conn.execute(
            "INSERT INTO metrics_raw VALUES('s1', ?1, 10.0, 0.0, 0.1, 0.1, 0.1, 1000, 500, 500, 50.0, 0, 0, 0.0, 1000, 200, 800, 20.0, 10.0, 10.0, 100)",
            [bucket_1h + 60],
        )
        .unwrap();
        // Roll up -> metrics_15m and metrics_1h now hold CPU avg = 10.0 for bucket_1h.
        super::super::storage::rollup_and_prune(&mut conn, now).unwrap();
        // Second sample inside the SAME 15m & 1h bucket: CPU = 90%
        conn.execute(
            "INSERT INTO metrics_raw VALUES('s1', ?1, 90.0, 0.0, 0.9, 0.5, 0.3, 1000, 500, 500, 50.0, 0, 0, 0.0, 1000, 200, 800, 20.0, 10.0, 10.0, 220)",
            [bucket_1h + 180],
        )
        .unwrap();

        let m7 = query_metrics_series_sync(&conn, "s1", "7d", now).unwrap();
        let pts7 = m7["points"].as_array().unwrap();
        assert_eq!(pts7.len(), 1, "7d bucket must not be duplicated");
        assert_eq!(pts7[0]["ts"], bucket_1h);
        assert_eq!(
            pts7[0]["cpu_pct"], 50.0,
            "7d latest rolled-up 15m bucket must recompute with new raw sample (avg of 10 and 90)"
        );

        let m30 = query_metrics_series_sync(&conn, "s1", "30d", now).unwrap();
        let pts30 = m30["points"].as_array().unwrap();
        assert_eq!(
            pts30.len(),
            2,
            "30d must keep old 10d bucket and emit exactly one current 1h bucket"
        );
        assert_eq!(pts30[0]["ts"], old_1h);
        assert_eq!(pts30[0]["cpu_pct"], 22.5);
        assert_eq!(pts30[1]["ts"], bucket_1h);
        assert_eq!(
            pts30[1]["cpu_pct"], 50.0,
            "30d latest rolled-up 1h bucket must recompute with new raw sample (avg of 10 and 90)"
        );
    }
}
