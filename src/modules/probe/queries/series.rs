//! Time-series queries for resource metrics and TCP network quality charts.

use super::{is_measurable_net_status, weighted_median};
use crate::modules::probe::storage::ProbeDb;
use chrono::{DateTime, Timelike};
use chrono_tz::Tz;
use probe_core::{net_quality::NET_TARGETS, sysinfo::round2, unix_now_secs};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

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
        let mut data = query_metrics_series_sync(conn, &sid, &range_owned, now)?;
        data["sample_interval_secs"] = json!(
            super::load_agent_config(conn)?
                .intervals
                .resource_interval_secs
        );
        Ok(data)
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
    family: u8,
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
            "SELECT MAX(ts) FROM net_quality_samples
             WHERE server_id=?1 AND ip_version=?2 AND target_id NOT IN ('ct-sh','cm-sh')",
            params![server_id, family],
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
             WHERE server_id=?1 AND ts=?2 AND ip_version=?3 AND target_id NOT IN ('ct-sh','cm-sh')
             ORDER BY carrier, region, ip_version",
        )?;
        latest = stmt_lat
            .query_map(params![server_id, lts, family], |r| {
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
         WHERE server_id=?1 AND ts>?2 AND ts<=?3 AND ip_version=?4 AND target_id NOT IN ('ct-sh','cm-sh')
         ORDER BY ts ASC",
    )?;
    let mut buckets: BTreeMap<(String, i64), NetBucketAcc> = BTreeMap::new();
    let mut peak_map: HashMap<String, PeakAcc> = HashMap::new();
    let mut offpeak_map: HashMap<String, PeakAcc> = HashMap::new();
    let mut total_samples = 0usize;

    let mut rows = stmt.query(params![server_id, since, now, family])?;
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

        if status == "ok" && sent > 0 && recv > 0 {
            b.measurable_samples += 1;
            b.measurable_sent = b.measurable_sent.saturating_add(sent);
            b.measurable_recv = b.measurable_recv.saturating_add(recv);
            p.measurable_samples += 1;
            p.measurable_sent = p.measurable_sent.saturating_add(sent);
            p.measurable_recv = p.measurable_recv.saturating_add(recv);
            b.ok_samples += 1;
            if let Some(m) = med_ms {
                b.latencies.push((m, recv));
                p.latencies.push((m, recv));
            }
            if let Some(j) = jitter_ms {
                b.jitters.push((j, recv));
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
        "methodology": "由目标 VPS 主动向国内电信/联通/移动观测点发起 TCPing 探测；每轮仅统计有成功握手的测点，按实际请求数计算失败率。",
        "latest": latest,
        "peak_comparison": peak_comparison,
        "series": series_by_carrier,
    }))
}

fn current_targets(data: &mut Value, family: u8, enabled: &[String]) {
    let samples = data["latest"].take();
    let mut latest = Vec::new();
    let mut catalog = Vec::new();
    for t in NET_TARGETS
        .iter()
        .filter(|t| t.ip_version == family && enabled.iter().any(|id| id == t.id))
    {
        let id = t.sample_id();
        catalog.push(json!({"id":id, "label":t.label, "carrier":t.carrier, "region":t.region, "ip_version":family}));
        let sample = samples
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["target_id"] == id);
        latest.push(sample.cloned().unwrap_or_else(|| json!({
            "target_id":id, "carrier":t.carrier, "region":t.region, "ip_version":family, "status":"pending"
        })));
    }
    data["latest"] = Value::Array(latest);
    data["targets_catalog"] = Value::Array(catalog);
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
        let cfg = super::load_agent_config(conn)?;
        let query = |family| -> rusqlite::Result<Value> {
            let mut data = query_net_quality_sync(family, conn, &sid, &range_owned, tz, now)?;
            data["sample_interval_secs"] = json!(cfg.intervals.net_quality_interval_secs);
            current_targets(&mut data, family, &cfg.enabled_net_targets);
            Ok(data)
        };
        let mut data = query(4)?;
        data["ipv6"] = query(6)?;
        Ok(data)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::probe::queries::{carrier_history, latest_medians};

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
    fn same_round_keeps_families_and_replaced_endpoints_separate() {
        let conn = mem_db();
        let now = 1_766_102_400i64 / 86400 * 86400 + 13 * 3600;
        for (id, family, received, ms) in [
            ("ct-sh", 4, 20, 999),
            ("ct-sh-v2", 4, 18, 40),
            ("ct-sh-v6", 6, 15, 80),
        ] {
            conn.execute("INSERT INTO net_quality_samples(server_id,ts,target_id,carrier,region,ip_version,method,status,sent,received,loss_pct,median_ms)
                VALUES('s',?1,?2,'telecom','sh',?3,'tcping','ok',20,?4,100-5*?4,?5)",
                params![now,id,family,received,ms]).unwrap();
        }
        for (family, id, ms, fail) in [(4, "ct-sh-v2", 40.0, 10.0), (6, "ct-sh-v6", 80.0, 25.0)] {
            let mut q =
                query_net_quality_sync(family, &conn, "s", "24h", chrono_tz::Asia::Shanghai, now)
                    .unwrap();
            current_targets(&mut q, family, &["ct-sh".into(), "ct-sh-v6".into()]);
            assert_eq!(q["latest"][0]["target_id"], id);
            assert_eq!(q["latest"][0]["median_ms"], ms);
            assert_eq!(q["series"]["telecom"][0]["median_ms"], ms);
            assert_eq!(q["peak_comparison"][0]["peak_fail_rate_pct"], fail);
            let history = carrier_history(&conn, "s", 30, family).unwrap();
            assert_eq!(history[0]["telecom"]["fail_pct"], fail);
        }
        conn.execute(
            "UPDATE net_quality_samples SET ts=ts+1 WHERE ip_version=6",
            [],
        )
        .unwrap();
        conn.execute(
            "UPDATE net_quality_samples SET ts=ts+2 WHERE target_id='ct-sh'",
            [],
        )
        .unwrap();
        for (family, ts) in [(4, now), (6, now + 1)] {
            let q = query_net_quality_sync(
                family,
                &conn,
                "s",
                "24h",
                chrono_tz::Asia::Shanghai,
                now + 2,
            )
            .unwrap();
            assert_eq!(q["latest"].as_array().unwrap().len(), 1);
            assert_eq!(q["latest"][0]["ts"], ts);
            assert_eq!(q["latest"][0]["ip_version"], family);
        }
        assert_eq!(
            carrier_history(&conn, "s", 1, 4).unwrap()[0]["telecom"]["fail_pct"],
            10.0
        );
    }

    #[test]
    fn recent_rounds_are_bounded_and_aligned() {
        let conn = mem_db();
        assert!(carrier_history(&conn, "s", 30, 4).unwrap().is_empty());
        for ts in 1..=32 {
            for (id, carrier, status, rx, ms) in [
                ("a", "telecom", "ok", 2, Some(10.0)),
                ("b", "telecom", "ok", 8, Some(90.0)),
                ("c", "mobile", "refused", 0, None),
                ("d", "unicom", "timeout", 0, None),
            ] {
                if ts == 32 && id == "d" {
                    continue;
                }
                conn.execute("INSERT INTO net_quality_samples(server_id,ts,target_id,carrier,region,ip_version,method,status,sent,received,loss_pct,median_ms)
                VALUES('s',?1,?2,?3,'bj',4,'tcping',?4,10,?5,0,?6)",params![ts,id,carrier,status,rx,ms]).unwrap();
            }
        }
        let h = carrier_history(&conn, "s", 30, 4).unwrap();
        assert_eq!(h.len(), 30);
        assert_eq!(h[0]["ts"], 3);
        assert_eq!(h[29]["ts"], 32);
        assert_eq!(h[29]["telecom"]["ms"], 90.0);
        assert_eq!(h[29]["telecom"]["fail_pct"], 50.0);
        assert!(h[29]["mobile"]["fail_pct"].is_null());
        assert!(h[28]["unicom"]["fail_pct"].is_null());
        assert_eq!(h[28]["unicom"]["statuses"], json!(["timeout"]));
        assert!(h[29]["unicom"].is_null());
        assert!(latest_medians(&h)["unicom"].is_null());
    }

    #[test]
    fn net_quality_full_range_1d_7d_30d_has_zero_truncation_and_includes_latest() {
        let mut conn = mem_db();
        let now = 1_766_102_400i64;
        let tx = conn.transaction().unwrap();
        for round in 0..(30 * 96) {
            let ts = now - (30 * 96 - 1 - round) * 900;
            for (tid, carrier) in [
                ("ct-bj", "telecom"),
                ("ct-sh-v2", "telecom"),
                ("ct-gd", "telecom"),
                ("cu-bj", "unicom"),
                ("cu-sh", "unicom"),
                ("cu-gd", "unicom"),
                ("cm-bj", "mobile"),
                ("cm-sh-v2", "mobile"),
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
            query_net_quality_sync(4, &conn, "s1", "24h", chrono_tz::Asia::Hong_Kong, now).unwrap();
        assert_eq!(q1["total_samples"], 96 * 9);
        assert_eq!(q1["latest"].as_array().unwrap().len(), 9);
        assert_eq!(q1["latest"][0]["ts"], now);
        assert_eq!(
            q1["series"]["telecom"].as_array().unwrap().last().unwrap()["latest_ts"],
            now
        );

        let q7 =
            query_net_quality_sync(4, &conn, "s1", "7d", chrono_tz::Asia::Hong_Kong, now).unwrap();
        assert_eq!(q7["total_samples"], 7 * 96 * 9);
        assert!(q7["series"]["telecom"].as_array().unwrap().len() <= 170);
        assert_eq!(
            q7["series"]["telecom"].as_array().unwrap().last().unwrap()["latest_ts"],
            now
        );

        let q30 =
            query_net_quality_sync(4, &conn, "s1", "30d", chrono_tz::Asia::Hong_Kong, now).unwrap();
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
        conn.execute(
            "INSERT INTO net_quality_samples(server_id, ts, target_id, carrier, region, ip_version, method, status, sent, received, loss_pct, median_ms)
             VALUES('s1', ?1, 'ct-sh', 'telecom', 'sh', 4, 'tcping', 'ok', 20, 20, 0.0, 200.0)",
            [now - 100],
        )
        .unwrap();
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

        conn.execute("INSERT INTO net_quality_samples(server_id, ts, target_id, carrier, region, ip_version, method, status, sent, received, loss_pct)
            VALUES ('s1', ?1, 'ct-sh','telecom','sh',4,'tcping','timeout',20,0,100)",[now]).unwrap();
        let history = carrier_history(&conn, "s1", 30, 4).unwrap();
        assert_eq!(history.last().unwrap()["telecom"]["fail_pct"], 10.0);
        let latest = latest_medians(&history);
        assert_eq!(latest["checked_at"], now);
        assert_eq!(latest["telecom"], 40.0);

        let mut pairs = vec![(10.0, 2u64), (100.0, 18u64)];
        assert_eq!(weighted_median(&mut pairs), Some(100.0));

        let q =
            query_net_quality_sync(4, &conn, "s1", "24h", chrono_tz::Asia::Hong_Kong, now).unwrap();
        let series_ct = q["series"]["telecom"].as_array().unwrap();
        let latest_bucket = series_ct.last().unwrap();
        assert_eq!(latest_bucket["fail_rate_pct"], 10.0);
        assert_eq!(latest_bucket["unmeasurable_samples"], 1);
        let refused_row = q["latest"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["target_id"] == "ct-gd")
            .unwrap();
        assert!(refused_row["loss_pct"].is_null());
        assert_eq!(q["total_samples"], 2);
        let mut q = q;
        current_targets(&mut q, 4, &["ct-sh".into(), "cm-sh".into()]);
        assert_eq!(q["latest"][0]["target_id"], "ct-sh-v2");
        assert_eq!(q["latest"][1]["target_id"], "cm-sh-v2");
        assert!(
            q["latest"]
                .as_array()
                .unwrap()
                .iter()
                .all(|r| r["status"] == "pending" && r["ts"].is_null())
        );
        let v6 =
            query_net_quality_sync(6, &conn, "s1", "24h", chrono_tz::Asia::Hong_Kong, now).unwrap();
        assert_eq!(v6["total_samples"], 1);
        assert!(v6["series"]["telecom"][0]["median_ms"].is_null());
    }

    fn rollup_db() -> Connection {
        let conn = mem_db();
        conn.execute_batch(
            "CREATE TABLE service_checks (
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
    fn timeout_is_excluded_per_round_until_recovery() {
        let conn = mem_db();
        let now = 1_766_102_400i64 / 86400 * 86400 + 13 * 3600;
        for (offset, status, sent, received) in
            [(120, "timeout", 20, 0), (60, "ok", 5, 4), (0, "ok", 15, 15)]
        {
            conn.execute("INSERT INTO net_quality_samples(server_id,ts,target_id,carrier,region,ip_version,method,status,sent,received,loss_pct)
                VALUES ('s',?1,'ct-sh-v2','telecom','sh',4,'tcping',?2,?3,?4,?5)",
                params![now-offset,status,sent,received,100.0*(sent-received) as f64/sent as f64]).unwrap();
        }
        let history = carrier_history(&conn, "s", 30, 4).unwrap();
        assert_eq!(history[0]["telecom"]["valid_targets"], 0);
        assert_eq!(history[1]["telecom"]["fail_pct"], 20.0);
        assert_eq!(history[2]["telecom"]["fail_pct"], 0.0);
        let q =
            query_net_quality_sync(4, &conn, "s", "24h", chrono_tz::Asia::Shanghai, now).unwrap();
        let peak = &q["peak_comparison"][0];
        assert_eq!(peak["peak_fail_rate_pct"], 5.0);
        assert!(peak["offpeak_fail_rate_pct"].is_null());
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
        let (_, pruned) =
            crate::modules::probe::storage::rollup_and_prune(&mut conn, after).unwrap();
        assert_eq!(pruned, 8);
        let stored = query_metrics_series_sync(&conn, "s1", "30d", after).unwrap();
        assert_eq!(stored["points"], before["points"]);

        conn.execute(
            "INSERT INTO metrics_raw VALUES('s1', ?1, 99, 0, 0, 0, 0, 1000, 500, 500, 50, 0, 0, 0, NULL, NULL, NULL, NULL, NULL, NULL, 100)",
            [hour],
        )
        .unwrap();
        crate::modules::probe::storage::rollup_and_prune(&mut conn, hour + 31 * 86_400).unwrap();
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
        let bucket_1h = 1_766_102_400i64;
        let now = bucket_1h + 600;
        let old_1h = bucket_1h - 10 * 86_400;
        conn.execute(
            "INSERT INTO metrics_1h VALUES('s1', ?1, 10, 22.5, 40.0, 0.0, 50.0, 55.0, 0.0, 30.0, 0.2, 100.0, 50.0)",
            [old_1h],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO metrics_raw VALUES('s1', ?1, 10.0, 0.0, 0.1, 0.1, 0.1, 1000, 500, 500, 50.0, 0, 0, 0.0, 1000, 200, 800, 20.0, 10.0, 10.0, 100)",
            [bucket_1h + 60],
        )
        .unwrap();
        crate::modules::probe::storage::rollup_and_prune(&mut conn, now).unwrap();
        conn.execute(
            "INSERT INTO metrics_raw VALUES('s1', ?1, 90.0, 0.0, 0.9, 0.5, 0.3, 1000, 500, 500, 50.0, 0, 0, 0.0, 1000, 200, 800, 20.0, 10.0, 10.0, 220)",
            [bucket_1h + 180],
        )
        .unwrap();

        let m7 = query_metrics_series_sync(&conn, "s1", "7d", now).unwrap();
        let pts7 = m7["points"].as_array().unwrap();
        assert_eq!(pts7.len(), 1, "7d bucket must not be duplicated");
        assert_eq!(pts7[0]["ts"], bucket_1h);
        assert_eq!(pts7[0]["cpu_pct"], 50.0);

        let m30 = query_metrics_series_sync(&conn, "s1", "30d", now).unwrap();
        let pts30 = m30["points"].as_array().unwrap();
        assert_eq!(pts30.len(), 2);
        assert_eq!(pts30[0]["ts"], old_1h);
        assert_eq!(pts30[0]["cpu_pct"], 22.5);
        assert_eq!(pts30[1]["ts"], bucket_1h);
        assert_eq!(pts30[1]["cpu_pct"], 50.0);
    }
}
