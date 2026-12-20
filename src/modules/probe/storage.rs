//! Dedicated probe.sqlite3 storage engine, schema migration, rollups, retention, backup & restore.
//! Completely isolated from personal-hub.sqlite3 and business device sync cursors.

use crate::core::storage::SqliteWorker;
use probe_core::{AgentConfig, unix_now_secs};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::task::spawn_blocking;

const PROBE_APP_ID: i32 = 0x5048_5052; // "PHPR"
const PROBE_SCHEMA_VERSION: i32 = 2;

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS probe_meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS probe_settings (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    config_version INTEGER NOT NULL DEFAULT 1,
    config_json TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS probe_api_keys (
    provider TEXT PRIMARY KEY,
    encrypted_value TEXT NOT NULL,
    hint TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS servers (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    region_code TEXT NOT NULL DEFAULT '',
    region_label TEXT NOT NULL DEFAULT '',
    group_name TEXT NOT NULL DEFAULT '',
    provider TEXT NOT NULL DEFAULT '',
    plan_name TEXT NOT NULL DEFAULT '',
    notes TEXT NOT NULL DEFAULT '',
    is_local INTEGER NOT NULL DEFAULT 0,
    enabled INTEGER NOT NULL DEFAULT 1,
    sort_order INTEGER NOT NULL DEFAULT 0,
    -- Enrollment & device auth (SHA-256 digests only; plaintext never persisted)
    enrollment_token_hash BLOB,
    enrollment_expires_at INTEGER,
    device_token_hash BLOB,
    revoked INTEGER NOT NULL DEFAULT 0,
    agent_version TEXT,
    last_seen_at INTEGER,
    last_boot_id TEXT NOT NULL DEFAULT '',
    -- Static hardware/OS snapshot
    static_info_json TEXT,
    -- Cached latest snapshot for instant overview card reads
    latest_metrics_json TEXT,
    latest_rates_json TEXT,
    latest_disk_json TEXT,
    -- Public IPs
    ipv4 TEXT,
    ipv6 TEXT,
    ipv4_error TEXT,
    ipv6_error TEXT,
    ipv4_changed_at INTEGER,
    ipv6_changed_at INTEGER,
    -- Traffic quota configuration
    traffic_quota_bytes INTEGER,
    traffic_reset_day INTEGER NOT NULL DEFAULT 1,
    traffic_mode TEXT NOT NULL DEFAULT 'both' CHECK (traffic_mode IN ('outbound', 'inbound', 'both')),
    -- Billing fields (exact integer scaled by 10,000; never float)
    purchase_price_scaled INTEGER,
    renewal_price_scaled INTEGER,
    currency TEXT NOT NULL DEFAULT 'USD',
    billing_cycle TEXT,
    purchased_at TEXT,
    expires_at TEXT,
    auto_renew INTEGER NOT NULL DEFAULT 0,
    billing_notes TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS agent_reports_dedup (
    server_id TEXT NOT NULL,
    report_id TEXT NOT NULL,
    received_at INTEGER NOT NULL,
    PRIMARY KEY (server_id, report_id),
    FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS metrics_raw (
    server_id TEXT NOT NULL,
    ts INTEGER NOT NULL,
    cpu_pct REAL NOT NULL,
    cpu_steal_pct REAL NOT NULL,
    load1 REAL NOT NULL,
    load5 REAL NOT NULL,
    load15 REAL NOT NULL,
    mem_total_bytes INTEGER NOT NULL,
    mem_avail_bytes INTEGER NOT NULL,
    mem_used_bytes INTEGER NOT NULL,
    mem_used_pct REAL NOT NULL,
    swap_total_bytes INTEGER NOT NULL,
    swap_used_bytes INTEGER NOT NULL,
    swap_used_pct REAL NOT NULL,
    disk_total_bytes INTEGER,
    disk_used_bytes INTEGER,
    disk_avail_bytes INTEGER,
    disk_used_pct REAL,
    rx_bps REAL,
    tx_bps REAL,
    uptime_secs INTEGER NOT NULL,
    PRIMARY KEY (server_id, ts),
    FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS metrics_15m (
    server_id TEXT NOT NULL,
    bucket_ts INTEGER NOT NULL,
    samples INTEGER NOT NULL,
    cpu_avg REAL NOT NULL,
    cpu_max REAL NOT NULL,
    steal_avg REAL NOT NULL,
    mem_avg REAL NOT NULL,
    mem_max REAL NOT NULL,
    swap_avg REAL NOT NULL,
    disk_avg REAL,
    load1_avg REAL NOT NULL,
    rx_bps_avg REAL,
    tx_bps_avg REAL,
    PRIMARY KEY (server_id, bucket_ts),
    FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS metrics_1h (
    server_id TEXT NOT NULL,
    bucket_ts INTEGER NOT NULL,
    samples INTEGER NOT NULL,
    cpu_avg REAL NOT NULL,
    cpu_max REAL NOT NULL,
    steal_avg REAL NOT NULL,
    mem_avg REAL NOT NULL,
    mem_max REAL NOT NULL,
    swap_avg REAL NOT NULL,
    disk_avg REAL,
    load1_avg REAL NOT NULL,
    rx_bps_avg REAL,
    tx_bps_avg REAL,
    PRIMARY KEY (server_id, bucket_ts),
    FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS traffic_state (
    server_id TEXT NOT NULL,
    nic_name TEXT NOT NULL,
    last_ts INTEGER NOT NULL,
    last_rx INTEGER NOT NULL,
    last_tx INTEGER NOT NULL,
    boot_id TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (server_id, nic_name),
    FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS traffic_daily (
    server_id TEXT NOT NULL,
    day TEXT NOT NULL,
    rx_bytes INTEGER NOT NULL DEFAULT 0,
    tx_bytes INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (server_id, day),
    FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS net_quality_samples (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    server_id TEXT NOT NULL,
    ts INTEGER NOT NULL,
    target_id TEXT NOT NULL,
    carrier TEXT NOT NULL,
    region TEXT NOT NULL,
    ip_version INTEGER NOT NULL,
    method TEXT NOT NULL,
    status TEXT NOT NULL,
    sent INTEGER NOT NULL,
    received INTEGER NOT NULL,
    loss_pct REAL NOT NULL,
    min_ms REAL,
    avg_ms REAL,
    median_ms REAL,
    p95_ms REAL,
    max_ms REAL,
    jitter_ms REAL,
    error TEXT,
    FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_net_quality_server_ts ON net_quality_samples(server_id, ts DESC);
CREATE INDEX IF NOT EXISTS idx_net_quality_lookup ON net_quality_samples(server_id, carrier, ts DESC);

CREATE TABLE IF NOT EXISTS net_quality_daily (
    server_id TEXT NOT NULL,
    day TEXT NOT NULL,
    carrier TEXT NOT NULL,
    region TEXT NOT NULL,
    ip_version INTEGER NOT NULL,
    samples INTEGER NOT NULL,
    ok_samples INTEGER NOT NULL,
    median_ms_avg REAL,
    loss_pct_avg REAL,
    jitter_ms_avg REAL,
    peak_median_ms_avg REAL,
    offpeak_median_ms_avg REAL,
    PRIMARY KEY (server_id, day, carrier, region, ip_version),
    FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS service_checks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    server_id TEXT NOT NULL,
    service_id TEXT NOT NULL,
    category TEXT NOT NULL,
    ip_version INTEGER NOT NULL,
    status TEXT NOT NULL,
    region TEXT,
    http_status INTEGER,
    detail TEXT,
    checked_at INTEGER NOT NULL,
    FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_service_checks_server_svc ON service_checks(server_id, service_id, ip_version, checked_at DESC);

CREATE TABLE IF NOT EXISTS ip_quality_snapshots (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    server_id TEXT NOT NULL,
    ip_version INTEGER NOT NULL,
    ip TEXT NOT NULL,
    kind TEXT NOT NULL, -- meta | risk
    source TEXT NOT NULL,
    status TEXT NOT NULL, -- ok | not_configured | quota_exceeded | failed | unsupported
    score INTEGER,
    score_scale TEXT,
    risk_level TEXT,
    is_current INTEGER NOT NULL DEFAULT 1,
    checked_at INTEGER NOT NULL,
    payload_json TEXT NOT NULL,
    error TEXT,
    FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_ip_quality_current ON ip_quality_snapshots(server_id, ip_version, is_current, source, checked_at DESC);
CREATE INDEX IF NOT EXISTS idx_ip_quality_history ON ip_quality_snapshots(server_id, ip_version, checked_at DESC);

CREATE TABLE IF NOT EXISTS probe_tasks (
    task_id TEXT PRIMARY KEY,
    server_id TEXT NOT NULL,
    task_json TEXT NOT NULL,
    state TEXT NOT NULL, -- pending | dispatched | running | completed | failed | cancelled
    message TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_probe_tasks_server_state ON probe_tasks(server_id, state, created_at);

CREATE TABLE IF NOT EXISTS speedtest_runs (
    task_id TEXT PRIMARY KEY,
    server_id TEXT NOT NULL,
    preset TEXT NOT NULL,
    status TEXT NOT NULL,
    download_mbps REAL,
    upload_mbps REAL,
    bytes_downloaded INTEGER NOT NULL,
    bytes_uploaded INTEGER NOT NULL,
    duration_ms INTEGER NOT NULL,
    provider TEXT NOT NULL,
    error TEXT,
    created_at INTEGER NOT NULL,
    FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_speedtest_runs_server ON speedtest_runs(server_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_dedup_received_at ON agent_reports_dedup(received_at);
"#;

pub(crate) struct ProbeDb {
    worker: SqliteWorker,
}

impl ProbeDb {
    pub(crate) async fn open(path: PathBuf) -> Result<Self, String> {
        let worker_path = path.clone();
        let connection = spawn_blocking(move || open_probe_file(&worker_path))
            .await
            .map_err(|_| format!("probe db {}: open worker failed", path.display()))??;
        Ok(Self {
            worker: SqliteWorker::new(connection, path, "probe db"),
        })
    }

    pub(crate) fn path(&self) -> &Path {
        self.worker.path()
    }

    pub(crate) async fn call<T, F>(&self, op: &'static str, action: F) -> Result<T, String>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> rusqlite::Result<T> + Send + 'static,
    {
        self.worker.call(op, action).await
    }

    pub(crate) async fn close(self: std::sync::Arc<Self>) -> Result<(), String> {
        let pending = self.worker.prepare_close()?;
        drop(self);
        pending.finish(Duration::from_secs(5)).await
    }
}

const REQUIRED_TABLES_PROBE_SQL: &[&str] = &[
    "SELECT key, value FROM probe_meta LIMIT 0",
    "SELECT singleton, config_version, config_json, updated_at FROM probe_settings LIMIT 0",
    "SELECT provider, encrypted_value, hint, updated_at FROM probe_api_keys LIMIT 0",
    "SELECT id, name, region_code, region_label, group_name, provider, plan_name, notes, is_local, enabled, sort_order, enrollment_token_hash, enrollment_expires_at, device_token_hash, revoked, agent_version, last_seen_at, last_boot_id, static_info_json, latest_metrics_json, latest_rates_json, latest_disk_json, install_hash, install_expires_at, ipv4, ipv6, ipv4_error, ipv6_error, ipv4_changed_at, ipv6_changed_at, ipv6_local_json, ipv6_source, traffic_quota_bytes, traffic_reset_day, traffic_mode, purchase_price_scaled, renewal_price_scaled, currency, billing_cycle, purchased_at, expires_at, auto_renew, billing_notes, created_at, updated_at FROM servers LIMIT 0",
    "SELECT server_id, report_id, received_at FROM agent_reports_dedup LIMIT 0",
    "SELECT server_id, ts, cpu_pct, cpu_steal_pct, load1, load5, load15, mem_total_bytes, mem_avail_bytes, mem_used_bytes, mem_used_pct, swap_total_bytes, swap_used_bytes, swap_used_pct, disk_total_bytes, disk_used_bytes, disk_avail_bytes, disk_used_pct, rx_bps, tx_bps, uptime_secs FROM metrics_raw LIMIT 0",
    "SELECT server_id, bucket_ts, samples, cpu_avg, cpu_max, steal_avg, mem_avg, mem_max, swap_avg, disk_avg, load1_avg, rx_bps_avg, tx_bps_avg FROM metrics_15m LIMIT 0",
    "SELECT server_id, bucket_ts, samples, cpu_avg, cpu_max, steal_avg, mem_avg, mem_max, swap_avg, disk_avg, load1_avg, rx_bps_avg, tx_bps_avg FROM metrics_1h LIMIT 0",
    "SELECT server_id, nic_name, last_ts, last_rx, last_tx, boot_id FROM traffic_state LIMIT 0",
    "SELECT server_id, day, rx_bytes, tx_bytes FROM traffic_daily LIMIT 0",
    "SELECT id, server_id, ts, target_id, carrier, region, ip_version, method, status, sent, received, loss_pct, min_ms, avg_ms, median_ms, p95_ms, max_ms, jitter_ms, error FROM net_quality_samples LIMIT 0",
    "SELECT server_id, day, carrier, region, ip_version, samples, ok_samples, median_ms_avg, loss_pct_avg, jitter_ms_avg, peak_median_ms_avg, offpeak_median_ms_avg FROM net_quality_daily LIMIT 0",
    "SELECT id, server_id, service_id, category, ip_version, status, region, http_status, detail, checked_at FROM service_checks LIMIT 0",
    "SELECT id, server_id, ip_version, ip, kind, source, status, score, score_scale, risk_level, is_current, checked_at, payload_json, error FROM ip_quality_snapshots LIMIT 0",
    "SELECT task_id, server_id, task_json, state, message, result_json, created_at, updated_at FROM probe_tasks LIMIT 0",
    "SELECT task_id, server_id, preset, status, download_mbps, upload_mbps, bytes_downloaded, bytes_uploaded, duration_ms, provider, error, created_at FROM speedtest_runs LIMIT 0",
];

fn validate_probe_schema(conn: &Connection) -> Result<(), String> {
    for sql in REQUIRED_TABLES_PROBE_SQL {
        conn.prepare(sql)
            .map_err(|e| format!("probe db schema check failed: {e}"))?;
    }
    let _ = load_agent_config(conn).map_err(|e| format!("probe db settings invalid: {e}"))?;
    Ok(())
}

fn open_probe_file(path: &Path) -> Result<Connection, String> {
    if !path.is_absolute() {
        return Err(format!(
            "probe db path must be absolute: {}",
            path.display()
        ));
    }
    match fs::metadata(path) {
        Ok(metadata) if !metadata.is_file() => {
            return Err(format!(
                "probe db path is not a regular file: {}",
                path.display()
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!(
                "cannot inspect probe db file {}: {error}",
                path.display()
            ));
        }
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("cannot create probe db directory: {e}"))?;
    }
    let mut conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("cannot open probe db: {e}"))?;
    conn.busy_timeout(Duration::from_secs(5))
        .map_err(|e| format!("cannot set busy_timeout: {e}"))?;
    conn.pragma_update(None, "journal_mode", "WAL")
        .map_err(|e| format!("cannot enable WAL mode: {e}"))?;
    conn.pragma_update(None, "synchronous", "NORMAL")
        .map_err(|e| format!("cannot set synchronous=NORMAL: {e}"))?;
    conn.pragma_update(None, "foreign_keys", true)
        .map_err(|e| format!("cannot enable foreign_keys: {e}"))?;

    let app_id: i32 = conn
        .pragma_query_value(None, "application_id", |r| r.get(0))
        .map_err(|e| format!("cannot read probe application_id: {e}"))?;
    let user_ver: i32 = conn
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .map_err(|e| format!("cannot read probe user_version: {e}"))?;
    if app_id != 0 && app_id != PROBE_APP_ID {
        return Err("probe db path belongs to a different SQLite application".to_owned());
    }
    if !(0..=PROBE_SCHEMA_VERSION).contains(&user_ver) {
        return Err(format!(
            "probe db schema version {user_ver} is unsupported (expected 0..={PROBE_SCHEMA_VERSION})"
        ));
    }
    if app_id == PROBE_APP_ID && user_ver == PROBE_SCHEMA_VERSION {
        validate_probe_schema(&conn)?;
        return Ok(conn);
    }
    if app_id == 0 && user_ver == 0 {
        let existing_tables: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'",
                [],
                |r| r.get(0),
            )
            .map_err(|e| format!("cannot inspect probe sqlite_master: {e}"))?;
        if existing_tables > 0 {
            let recognized: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='servers')
                        AND EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='probe_settings')",
                    [],
                    |r| r.get(0),
                )
                .map_err(|e| format!("cannot inspect probe tables: {e}"))?;
            if !recognized {
                return Err("probe db contains an unrecognized existing schema".to_owned());
            }
        }
    }

    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| format!("cannot start probe schema tx: {e}"))?;
    tx.execute_batch(SCHEMA_SQL)
        .map_err(|e| format!("cannot initialize probe schema: {e}"))?;
    let has_latest_disk: bool = tx
        .prepare("PRAGMA table_info(servers)")
        .and_then(|mut stmt| {
            let cols = stmt
                .query_map([], |r| r.get::<_, String>(1))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(cols.iter().any(|c| c == "latest_disk_json"))
        })
        .map_err(|e| format!("cannot inspect servers columns: {e}"))?;
    if !has_latest_disk {
        tx.execute("ALTER TABLE servers ADD COLUMN latest_disk_json TEXT", [])
            .map_err(|e| format!("cannot add latest_disk_json column: {e}"))?;
    }
    let now = unix_now_secs();
    let default_cfg = serde_json::to_string(&AgentConfig::default())
        .map_err(|e| format!("cannot encode default probe config: {e}"))?;
    tx.execute(
        "INSERT OR IGNORE INTO probe_settings(singleton, config_version, config_json, updated_at)
         VALUES(1, 1, ?1, ?2)",
        params![default_cfg, now],
    )
    .map_err(|e| format!("cannot seed probe settings: {e}"))?;
    tx.execute(
        "INSERT OR IGNORE INTO probe_meta(key, value) VALUES('created_at', ?1)",
        [now.to_string()],
    )
    .map_err(|e| format!("cannot seed probe meta: {e}"))?;
    if user_ver < 2 {
        tx.execute_batch(
            "ALTER TABLE servers ADD COLUMN install_hash BLOB;
             ALTER TABLE servers ADD COLUMN install_expires_at INTEGER;
             ALTER TABLE servers ADD COLUMN ipv6_local_json TEXT;
             ALTER TABLE servers ADD COLUMN ipv6_source TEXT;
             ALTER TABLE probe_tasks ADD COLUMN result_json TEXT;
             UPDATE servers SET renewal_price_scaled=COALESCE(renewal_price_scaled,purchase_price_scaled),
                notes=CASE WHEN billing_notes='' OR notes=billing_notes THEN notes
                           WHEN notes='' THEN billing_notes ELSE notes || char(10,10) || billing_notes END;
             UPDATE probe_tasks SET state='cancelled', message='服务已移除'
                WHERE state IN ('pending','dispatched','running') AND json_extract(task_json,'$.service_id')='copilot';"
        ).map_err(|e| format!("cannot migrate probe profiles: {e}"))?;
        let mut cfg = load_agent_config(&tx).map_err(|e| e.to_string())?;
        if cfg.enabled_services.iter().any(|s| s == "copilot") {
            cfg.enabled_services.retain(|s| s != "copilot");
            cfg.config_version += 1;
            tx.execute("UPDATE probe_settings SET config_json=?1, config_version=?2, updated_at=?3 WHERE singleton=1",
                params![serde_json::to_string(&cfg).map_err(|e|e.to_string())?, cfg.config_version, now]).map_err(|e|e.to_string())?;
        }
    }
    tx.pragma_update(None, "application_id", PROBE_APP_ID)
        .map_err(|e| format!("cannot set probe application_id: {e}"))?;
    tx.pragma_update(None, "user_version", PROBE_SCHEMA_VERSION)
        .map_err(|e| format!("cannot set probe user_version: {e}"))?;
    tx.commit()
        .map_err(|e| format!("cannot commit probe schema: {e}"))?;
    validate_probe_schema(&conn)?;
    Ok(conn)
}

#[test]
fn legacy_probe_profile_and_schedule_upgrade_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("probe.sqlite3");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(SCHEMA_SQL).unwrap();
    conn.execute_batch("PRAGMA user_version=1;
        INSERT INTO servers(id,name,notes,billing_notes,purchase_price_scaled,renewal_price_scaled,created_at,updated_at)
        VALUES('a','a','one','two',900,0,1,1),('b','b','same','same',1234,NULL,1,1),
        ('c','c','','only',NULL,555,1,1);
        INSERT INTO probe_tasks(task_id,server_id,task_json,state,created_at,updated_at)
        VALUES('t','a','{\"type\":\"service_check\",\"service_id\":\"copilot\"}','pending',1,1);").unwrap();
    let mut cfg = AgentConfig {
        enabled_services: vec!["copilot".into(), "google".into()],
        ..AgentConfig::default()
    };
    cfg.intervals.resource_interval_secs = 300;
    conn.execute(
        "INSERT INTO probe_settings VALUES(1,7,?1,1)",
        [serde_json::to_string(&cfg).unwrap()],
    )
    .unwrap();
    drop(conn);
    for _ in 0..2 {
        let conn = open_probe_file(&path).unwrap();
        let cfg = load_agent_config(&conn).unwrap();
        assert_eq!(cfg.config_version, 8);
        assert_eq!(cfg.enabled_services, ["google"]);
        assert_eq!(cfg.intervals.resource_interval_secs, 300);
        assert_eq!(
            conn.query_row("SELECT state FROM probe_tasks WHERE task_id='t'", [], |r| r
                .get::<_, String>(0))
                .unwrap(),
            "cancelled"
        );
        for (id, notes, price) in [
            ("a", "one\n\ntwo", 0),
            ("b", "same", 1234),
            ("c", "only", 555),
        ] {
            assert_eq!(
                conn.query_row(
                    "SELECT notes,renewal_price_scaled FROM servers WHERE id=?1",
                    [id],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
                )
                .unwrap(),
                (notes.to_owned(), price)
            );
        }
    }
}

pub(crate) fn load_agent_config(conn: &Connection) -> rusqlite::Result<AgentConfig> {
    let row: Option<(i64, String)> = conn
        .query_row(
            "SELECT config_version, config_json FROM probe_settings WHERE singleton=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((ver, json_str)) = row else {
        return Ok(AgentConfig::default());
    };
    let mut cfg: AgentConfig = serde_json::from_str(&json_str).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, Box::new(e))
    })?;
    cfg.config_version = ver;
    Ok(cfg)
}

pub(crate) fn ensure_local_server(conn: &Connection) -> rusqlite::Result<()> {
    let now = unix_now_secs();
    conn.execute(
        "INSERT OR IGNORE INTO servers(
            id, name, region_code, region_label, notes,
            is_local, enabled, sort_order, revoked, currency, auto_renew, created_at, updated_at
        ) VALUES(
            'local-hub', '主服务器 (本机)', '', '本机', 'Personal Hub 主节点自身采集',
            1, 1, -100, 0, 'USD', 0, ?1, ?1
        )",
        [now],
    )?;
    Ok(())
}

/// Roll up raw metrics to both resolutions and net quality to daily, then prune expired history.
pub(crate) fn rollup_and_prune(
    conn: &mut Connection,
    now_secs: i64,
) -> rusqlite::Result<(usize, usize)> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

    // AVG skips NULL independently for disk, RX and TX. A 15m row's total sample count
    // cannot weight these columns. As in the series query, keep more complete old buckets.
    for (table, seconds) in [("metrics_15m", 900), ("metrics_1h", 3600)] {
        let sql = format!(
            "INSERT OR REPLACE INTO {table}(
                server_id, bucket_ts, samples, cpu_avg, cpu_max, steal_avg, mem_avg, mem_max,
                swap_avg, disk_avg, load1_avg, rx_bps_avg, tx_bps_avg
            )
            SELECT server_id, (ts / ?1) * ?1 AS bts, COUNT(*),
                   ROUND(AVG(cpu_pct), 2), ROUND(MAX(cpu_pct), 2),
                   ROUND(AVG(cpu_steal_pct), 2),
                   ROUND(AVG(mem_used_pct), 2), ROUND(MAX(mem_used_pct), 2),
                   ROUND(AVG(swap_used_pct), 2), ROUND(AVG(disk_used_pct), 2),
                   ROUND(AVG(load1), 2), ROUND(AVG(rx_bps), 2), ROUND(AVG(tx_bps), 2)
            FROM metrics_raw AS raw
            GROUP BY server_id, bts
            HAVING COUNT(*) >= COALESCE((
                SELECT samples FROM {table}
                WHERE server_id = raw.server_id AND bucket_ts = (raw.ts / ?1) * ?1
            ), 0)"
        );
        tx.execute(&sql, [seconds])?;
    }

    // Daily net quality rollups (using UTC day for rollup bucket stability; peak hours 12:00-16:00 UTC = 20:00-24:00 CST).
    // TCP failure rate is sample-weighted across measurable outcomes ('ok'/'timeout') only;
    // unmeasurable targets ('refused'/'unsupported'/'network_error'/'no_samples') are excluded.
    tx.execute(
        "INSERT OR REPLACE INTO net_quality_daily(
            server_id, day, carrier, region, ip_version, samples, ok_samples,
            median_ms_avg, loss_pct_avg, jitter_ms_avg, peak_median_ms_avg, offpeak_median_ms_avg
        )
        SELECT
            server_id,
            strftime('%Y-%m-%d', ts, 'unixepoch') AS day,
            carrier, region, ip_version,
            COUNT(*),
            SUM(CASE WHEN status = 'ok' THEN 1 ELSE 0 END),
            ROUND(
                SUM(CASE WHEN status = 'ok' AND received > 0 AND median_ms IS NOT NULL THEN median_ms * received ELSE 0.0 END)
                / NULLIF(SUM(CASE WHEN status = 'ok' AND received > 0 AND median_ms IS NOT NULL THEN received ELSE 0 END), 0),
                2
            ),
            CASE
                WHEN SUM(CASE WHEN status IN ('ok', 'timeout') AND sent > 0 THEN sent ELSE 0 END) > 0 THEN
                    ROUND(
                        SUM(CASE WHEN status IN ('ok', 'timeout') AND sent > 0 THEN MAX(sent - received, 0) ELSE 0 END) * 100.0
                        / SUM(CASE WHEN status IN ('ok', 'timeout') AND sent > 0 THEN sent ELSE 0 END),
                        2
                    )
                ELSE NULL
            END,
            ROUND(
                SUM(CASE WHEN status = 'ok' AND received > 0 AND jitter_ms IS NOT NULL THEN jitter_ms * received ELSE 0.0 END)
                / NULLIF(SUM(CASE WHEN status = 'ok' AND received > 0 AND jitter_ms IS NOT NULL THEN received ELSE 0 END), 0),
                2
            ),
            ROUND(
                SUM(CASE WHEN status = 'ok' AND received > 0 AND median_ms IS NOT NULL AND CAST(strftime('%H', ts, 'unixepoch') AS INTEGER) BETWEEN 12 AND 15 THEN median_ms * received ELSE 0.0 END)
                / NULLIF(SUM(CASE WHEN status = 'ok' AND received > 0 AND median_ms IS NOT NULL AND CAST(strftime('%H', ts, 'unixepoch') AS INTEGER) BETWEEN 12 AND 15 THEN received ELSE 0 END), 0),
                2
            ),
            ROUND(
                SUM(CASE WHEN status = 'ok' AND received > 0 AND median_ms IS NOT NULL AND CAST(strftime('%H', ts, 'unixepoch') AS INTEGER) NOT BETWEEN 12 AND 15 THEN median_ms * received ELSE 0.0 END)
                / NULLIF(SUM(CASE WHEN status = 'ok' AND received > 0 AND median_ms IS NOT NULL AND CAST(strftime('%H', ts, 'unixepoch') AS INTEGER) NOT BETWEEN 12 AND 15 THEN received ELSE 0 END), 0),
                2
            )
        FROM net_quality_samples
        GROUP BY server_id, day, carrier, region, ip_version",
        [],
    )?;

    // Retention windows per specification (hour-aligned so pruning never splits a 15m/1h bucket)
    let raw_cutoff = ((now_secs - 7 * 86_400) / 3600) * 3600;
    let m15_cutoff = ((now_secs - 30 * 86_400) / 3600) * 3600;
    let m1h_cutoff = ((now_secs - 365 * 86_400) / 3600) * 3600;
    let net_cutoff = now_secs - 90 * 86_400;
    let svc_cutoff = now_secs - 90 * 86_400;
    let dedup_cutoff = now_secs - 14 * 86_400;
    let task_cutoff = now_secs - 30 * 86_400;

    let mut pruned = 0usize;
    pruned += tx.execute("DELETE FROM metrics_raw WHERE ts < ?1", [raw_cutoff])?;
    pruned += tx.execute("DELETE FROM metrics_15m WHERE bucket_ts < ?1", [m15_cutoff])?;
    pruned += tx.execute("DELETE FROM metrics_1h WHERE bucket_ts < ?1", [m1h_cutoff])?;
    pruned += tx.execute(
        "DELETE FROM net_quality_samples WHERE ts < ?1",
        [net_cutoff],
    )?;
    pruned += tx.execute(
        "DELETE FROM service_checks WHERE checked_at < ?1",
        [svc_cutoff],
    )?;
    pruned += tx.execute(
        "DELETE FROM agent_reports_dedup WHERE received_at < ?1",
        [dedup_cutoff],
    )?;
    pruned += tx.execute(
        "DELETE FROM probe_tasks WHERE state IN ('completed','failed','cancelled') AND updated_at < ?1",
        [task_cutoff],
    )?;

    tx.commit()?;
    Ok((1, pruned))
}

/// Explicitly prune monitoring history older than `days` (keeps servers, billing, settings, API keys, IP history).
pub(crate) fn prune_history_older_than(
    conn: &mut Connection,
    days: u32,
) -> rusqlite::Result<usize> {
    let cutoff = unix_now_secs() - (days as i64) * 86_400;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut deleted = 0usize;
    deleted += tx.execute("DELETE FROM metrics_raw WHERE ts < ?1", [cutoff])?;
    deleted += tx.execute("DELETE FROM metrics_15m WHERE bucket_ts < ?1", [cutoff])?;
    deleted += tx.execute("DELETE FROM metrics_1h WHERE bucket_ts < ?1", [cutoff])?;
    deleted += tx.execute("DELETE FROM net_quality_samples WHERE ts < ?1", [cutoff])?;
    deleted += tx.execute("DELETE FROM service_checks WHERE checked_at < ?1", [cutoff])?;
    deleted += tx.execute(
        "DELETE FROM agent_reports_dedup WHERE received_at < ?1",
        [cutoff],
    )?;
    deleted += tx.execute("DELETE FROM speedtest_runs WHERE created_at < ?1", [cutoff])?;
    tx.commit()?;
    Ok(deleted)
}

/// WAL-safe online backup using SQLite Backup API.
pub(crate) fn backup_probe_db(source: &Path, dest: &Path) -> Result<(), String> {
    let src_meta = fs::symlink_metadata(source)
        .map_err(|e| format!("cannot inspect probe db {}: {e}", source.display()))?;
    if !src_meta.file_type().is_file() {
        return Err(format!(
            "probe db source is not a regular file: {}",
            source.display()
        ));
    }
    if dest.exists() {
        return Err(format!(
            "backup destination already exists: {}",
            dest.display()
        ));
    }
    let parent = dest.parent().ok_or("backup destination missing parent")?;
    fs::create_dir_all(parent).map_err(|e| format!("cannot create backup dir: {e}"))?;
    let src = Connection::open_with_flags(
        source,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("cannot open probe db for backup: {e}"))?;
    let app_id: i32 = src
        .pragma_query_value(None, "application_id", |r| r.get(0))
        .map_err(|e| format!("cannot read probe backup application_id: {e}"))?;
    if app_id != PROBE_APP_ID {
        return Err("source database is not a valid probe database".to_owned());
    }
    validate_probe_schema(&src)?;
    let mut dst = Connection::open_with_flags(
        dest,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("cannot create backup db file: {e}"))?;
    {
        let backup = rusqlite::backup::Backup::new(&src, &mut dst)
            .map_err(|e| format!("cannot initialize sqlite backup: {e}"))?;
        backup
            .run_to_completion(64, Duration::from_millis(10), None)
            .map_err(|e| format!("probe backup failed: {e}"))?;
    }
    let check: String = dst
        .query_row("PRAGMA quick_check(1)", [], |r| r.get(0))
        .map_err(|e| format!("cannot verify probe backup: {e}"))?;
    if check != "ok" {
        let _ = fs::remove_file(dest);
        return Err("probe backup failed integrity check".to_owned());
    }
    Ok(())
}

/// Restore probe backup cleanly to a new destination path after integrity verification.
pub(crate) fn restore_probe_db(backup_file: &Path, target: &Path) -> Result<(), String> {
    if !backup_file.is_file() {
        return Err(format!("backup file not found: {}", backup_file.display()));
    }
    if target.exists() {
        return Err(format!(
            "restore target already exists: {}",
            target.display()
        ));
    }
    backup_probe_db(backup_file, target)
}
