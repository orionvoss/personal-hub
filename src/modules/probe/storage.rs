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

pub(crate) const PROBE_APP_ID: i32 = 0x5048_5052; // "PHPR"
pub(crate) const PROBE_SCHEMA_VERSION: i32 = 3;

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

CREATE TABLE IF NOT EXISTS servers (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    region_code TEXT NOT NULL DEFAULT '',
    region_label TEXT NOT NULL DEFAULT '',
    notes TEXT NOT NULL DEFAULT '',
    is_local INTEGER NOT NULL DEFAULT 0,
    enabled INTEGER NOT NULL DEFAULT 1,
    sort_order INTEGER NOT NULL DEFAULT 0,
    -- Enrollment & device auth (SHA-256 digests only; plaintext never persisted)
    install_hash BLOB,
    install_expires_at INTEGER,
    enrollment_token_hash BLOB,
    enrollment_expires_at INTEGER,
    device_token_hash BLOB,
    revoked INTEGER NOT NULL DEFAULT 0,
    agent_version TEXT,
    last_seen_at INTEGER,
    -- Static hardware/OS snapshot
    static_info_json TEXT,
    -- Cached latest snapshot for instant overview card reads
    latest_metrics_json TEXT,
    latest_rates_json TEXT,
    latest_disk_json TEXT,
    -- Public IPs
    ipv4 TEXT,
    ipv6 TEXT,
    ipv6_local_json TEXT,
    ipv6_source TEXT,
    ipv4_error TEXT,
    ipv6_error TEXT,
    ipv4_changed_at INTEGER,
    ipv6_changed_at INTEGER,
    -- Traffic quota configuration
    traffic_quota_bytes INTEGER,
    traffic_reset_day INTEGER NOT NULL DEFAULT 1,
    traffic_mode TEXT NOT NULL DEFAULT 'both' CHECK (traffic_mode IN ('outbound', 'inbound', 'both')),
    -- Billing fields (exact integer scaled by 10,000; never float)
    renewal_price_scaled INTEGER,
    currency TEXT NOT NULL DEFAULT 'USD',
    billing_cycle TEXT,
    expires_at TEXT,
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
    kind TEXT NOT NULL,
    source TEXT NOT NULL,
    status TEXT NOT NULL, -- ok | not_configured | quota_exceeded | failed | unsupported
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
    result_json TEXT,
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
    "SELECT id, name, region_code, region_label, notes, is_local, enabled, sort_order, enrollment_token_hash, enrollment_expires_at, device_token_hash, revoked, agent_version, last_seen_at, static_info_json, latest_metrics_json, latest_rates_json, latest_disk_json, install_hash, install_expires_at, ipv4, ipv6, ipv4_error, ipv6_error, ipv4_changed_at, ipv6_changed_at, ipv6_local_json, ipv6_source, traffic_quota_bytes, traffic_reset_day, traffic_mode, renewal_price_scaled, currency, billing_cycle, expires_at, created_at, updated_at FROM servers LIMIT 0",
    "SELECT server_id, report_id, received_at FROM agent_reports_dedup LIMIT 0",
    "SELECT server_id, ts, cpu_pct, cpu_steal_pct, load1, load5, load15, mem_total_bytes, mem_avail_bytes, mem_used_bytes, mem_used_pct, swap_total_bytes, swap_used_bytes, swap_used_pct, disk_total_bytes, disk_used_bytes, disk_avail_bytes, disk_used_pct, rx_bps, tx_bps, uptime_secs FROM metrics_raw LIMIT 0",
    "SELECT server_id, bucket_ts, samples, cpu_avg, cpu_max, steal_avg, mem_avg, mem_max, swap_avg, disk_avg, load1_avg, rx_bps_avg, tx_bps_avg FROM metrics_15m LIMIT 0",
    "SELECT server_id, bucket_ts, samples, cpu_avg, cpu_max, steal_avg, mem_avg, mem_max, swap_avg, disk_avg, load1_avg, rx_bps_avg, tx_bps_avg FROM metrics_1h LIMIT 0",
    "SELECT server_id, nic_name, last_ts, last_rx, last_tx, boot_id FROM traffic_state LIMIT 0",
    "SELECT server_id, day, rx_bytes, tx_bytes FROM traffic_daily LIMIT 0",
    "SELECT id, server_id, ts, target_id, carrier, region, ip_version, method, status, sent, received, loss_pct, min_ms, avg_ms, median_ms, p95_ms, max_ms, jitter_ms, error FROM net_quality_samples LIMIT 0",
    "SELECT id, server_id, service_id, category, ip_version, status, region, http_status, detail, checked_at FROM service_checks LIMIT 0",
    "SELECT id, server_id, ip_version, ip, kind, source, status, is_current, checked_at, payload_json, error FROM ip_quality_snapshots LIMIT 0",
    "SELECT task_id, server_id, task_json, state, message, result_json, created_at, updated_at FROM probe_tasks LIMIT 0",
    "SELECT task_id, server_id, preset, status, download_mbps, upload_mbps, bytes_downloaded, bytes_uploaded, duration_ms, provider, error, created_at FROM speedtest_runs LIMIT 0",
];

pub(crate) fn validate_probe_schema(conn: &Connection) -> Result<(), String> {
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
    if app_id == PROBE_APP_ID && user_ver == PROBE_SCHEMA_VERSION {
        validate_probe_schema(&conn)?;
        return Ok(conn);
    }
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| format!("cannot start probe schema tx: {e}"))?;
    if app_id == PROBE_APP_ID && user_ver == 2 {
        validate_probe_schema(&tx)?;
        tx.execute_batch(
            "DROP TABLE net_quality_daily;
            ALTER TABLE servers DROP COLUMN group_name;
            ALTER TABLE servers DROP COLUMN provider;
            ALTER TABLE servers DROP COLUMN plan_name;
            ALTER TABLE servers DROP COLUMN last_boot_id;
            ALTER TABLE servers DROP COLUMN purchase_price_scaled;
            ALTER TABLE servers DROP COLUMN purchased_at;
            ALTER TABLE servers DROP COLUMN auto_renew;
            ALTER TABLE servers DROP COLUMN billing_notes;",
        )
        .map_err(|e| format!("cannot retire unused probe storage: {e}"))?;
    } else if app_id == 0 && user_ver == 0 {
        let occupied: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name NOT GLOB 'sqlite_*')",
                [],
                |r| r.get(0),
            )
            .map_err(|e| format!("cannot inspect probe schema: {e}"))?;
        if occupied {
            return Err("probe db contains an unrecognized existing schema".into());
        }
        tx.execute_batch(SCHEMA_SQL)
            .map_err(|e| format!("cannot initialize probe schema: {e}"))?;
        let now = unix_now_secs();
        let default_cfg = serde_json::to_string(&AgentConfig::default())
            .map_err(|e| format!("cannot encode default probe config: {e}"))?;
        tx.execute(
            "INSERT INTO probe_settings(singleton, config_version, config_json, updated_at)
             VALUES(1, 1, ?1, ?2)",
            params![default_cfg, now],
        )
        .map_err(|e| format!("cannot seed probe settings: {e}"))?;
        tx.execute(
            "INSERT INTO probe_meta(key, value) VALUES('created_at', ?1)",
            [now.to_string()],
        )
        .map_err(|e| format!("cannot seed probe meta: {e}"))?;
    } else {
        return Err(format!("unsupported probe schema version {user_ver}"));
    }
    validate_probe_schema(&tx)?;
    tx.pragma_update(None, "application_id", PROBE_APP_ID)
        .map_err(|e| format!("cannot set probe application_id: {e}"))?;
    tx.pragma_update(None, "user_version", PROBE_SCHEMA_VERSION)
        .map_err(|e| format!("cannot set probe user_version: {e}"))?;
    tx.commit()
        .map_err(|e| format!("cannot commit probe schema: {e}"))?;
    Ok(conn)
}

#[test]
fn upgrade_v2_preserves_node_and_traffic() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("probe.sqlite3");
    let c = open_probe_file(&path).unwrap();
    ensure_local_server(&c).unwrap();
    c.execute_batch(
        "PRAGMA user_version=2;
        CREATE TABLE net_quality_daily(day TEXT);
        INSERT INTO traffic_daily VALUES('local-hub','2026-01-01',123,456);",
    )
    .unwrap();
    for col in [
        "group_name",
        "provider",
        "plan_name",
        "last_boot_id",
        "purchase_price_scaled",
        "purchased_at",
        "auto_renew",
        "billing_notes",
    ] {
        c.execute_batch(&format!("ALTER TABLE servers ADD COLUMN {col} TEXT"))
            .unwrap();
    }
    drop(c);
    let snapshot = dir.path().join("pre-upgrade.sqlite3");
    backup_probe_db(&path, &snapshot).unwrap();
    let old = Connection::open(&snapshot).unwrap();
    assert_eq!(
        old.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
            .unwrap(),
        2
    );
    let c = open_probe_file(&path).unwrap();
    assert_eq!(
        c.query_row(
            "SELECT rx_bytes FROM traffic_daily JOIN servers ON id=server_id",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        123
    );
    assert!(c.prepare("SELECT * FROM net_quality_daily").is_err());
    assert!(c.prepare("SELECT billing_notes FROM servers").is_err());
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
            is_local, enabled, sort_order, revoked, currency, created_at, updated_at
        ) VALUES(
            'local-hub', '主服务器 (本机)', '', '本机', 'Personal Hub 主节点自身采集',
            1, 1, -100, 0, 'USD', ?1, ?1
        )",
        [now],
    )?;
    Ok(())
}

/// Roll up raw metrics to both resolutions, then prune expired history.
pub(crate) fn rollup_and_prune(
    conn: &mut Connection,
    now_secs: i64,
) -> rusqlite::Result<(usize, usize)> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

    // Populate the work queue once, including samples buffered before this upgrade.
    // The trigger tracks replacements and late uploads in the same transaction as the raw row.
    if !tx.table_exists(None, "metric_dirty_hours")? {
        tx.execute_batch("CREATE TABLE metric_dirty_hours(server_id TEXT NOT NULL,hour INTEGER NOT NULL,PRIMARY KEY(server_id,hour)) WITHOUT ROWID;
        INSERT OR IGNORE INTO metric_dirty_hours SELECT server_id,(ts/3600)*3600 FROM metrics_raw;
        CREATE TRIGGER metrics_mark_dirty AFTER INSERT ON metrics_raw BEGIN
            INSERT INTO metric_dirty_hours VALUES(NEW.server_id,(NEW.ts/3600)*3600) ON CONFLICT DO NOTHING;
        END;
        CREATE INDEX metrics_expiry ON metrics_raw(ts);")?;
    }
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
            FROM metric_dirty_hours AS d CROSS JOIN metrics_raw AS raw USING(server_id)
            WHERE raw.ts>=d.hour AND raw.ts<d.hour+3600
            GROUP BY raw.server_id, bts
            HAVING COUNT(*) >= COALESCE((
                SELECT samples FROM {table}
                WHERE server_id = raw.server_id AND bucket_ts = (raw.ts / ?1) * ?1
            ), 0)"
        );
        tx.execute(&sql, [seconds])?;
    }

    tx.execute("DELETE FROM metric_dirty_hours", [])?;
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

/// Explicitly prune monitoring history older than `days` (keeps servers, billing, settings, IP history).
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
    let stage = tempfile::tempdir_in(parent).map_err(|e| e.to_string())?;
    let path = stage.path().join("probe.sqlite3");
    crate::core::backup::snapshot(source, &path)?;
    let dst = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| e.to_string())?;
    let (app, version): (i32, i32) = dst
        .query_row(
            "SELECT application_id,user_version FROM pragma_application_id,pragma_user_version",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|e| e.to_string())?;
    if app != PROBE_APP_ID || !(2..=PROBE_SCHEMA_VERSION).contains(&version) {
        return Err("invalid probe backup identity or version".into());
    }
    validate_probe_schema(&dst)?;
    let check: String = dst
        .query_row("PRAGMA integrity_check(1)", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    if check != "ok" {
        return Err("probe backup failed integrity check".into());
    }
    crate::core::storage::no_violations(&dst, "SELECT count(*) FROM pragma_foreign_key_check")?;
    drop(dst);
    fs::hard_link(&path, dest).map_err(|e| format!("cannot publish probe snapshot: {e}"))?;
    fs::File::open(parent)
        .and_then(|dir| dir.sync_all())
        .map_err(|e| e.to_string())?;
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

#[test]
fn future_reports_and_duplicate_service_results() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = open_probe_file(&dir.path().join("probe.sqlite3")).unwrap();
    ensure_local_server(&db).unwrap();
    let now = unix_now_secs();
    for n in 0..2 {
        let item=serde_json::from_value(serde_json::json!({"report_id":format!("r{n}"),"boot_id":"b","ts":now+86400,
        "traffic_sample":{"nics":[{"name":"eth0","rx_bytes":2,"tx_bytes":3}],"net_rx_bytes_total":2,"net_tx_bytes_total":3},
        "service_checks":[{"service_id":"github","category":"dev","ip_version":4,"status":"available","checked_at":now,"detail":n.to_string()}]})).unwrap();
        super::ingest::ingest_report_items(
            &mut db,
            "local-hub",
            "test",
            &[item],
            Some(chrono_tz::UTC),
            None,
        )
        .unwrap();
    }
    for sql in [
        "SELECT last_seen_at FROM servers",
        "SELECT last_ts FROM traffic_state",
    ] {
        let ts = db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        assert!((now..=unix_now_secs()).contains(&ts));
    }
    assert_eq!(
        db.query_row("SELECT count(*),detail FROM service_checks", [], |r| Ok((
            r.get::<_, i32>(0)?,
            r.get::<_, String>(1)?
        )))
        .unwrap(),
        (1, "1".into())
    );
}

#[test]
fn rollup_only_revisits_dirty_hours() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = open_probe_file(&dir.path().join("probe.sqlite3")).unwrap();
    ensure_local_server(&db).unwrap();
    let now = unix_now_secs() / 3600 * 3600;
    let insert = "INSERT OR REPLACE INTO metrics_raw VALUES('local-hub',?1,?2,0,0,0,0,1000,500,500,50,0,0,0,NULL,NULL,NULL,NULL,NULL,NULL,100)";
    for ts in [now - 7200, now] {
        db.execute(insert, (ts, 5)).unwrap();
    }
    rollup_and_prune(&mut db, now).unwrap();
    db.execute_batch("CREATE TEMP TRIGGER guard BEFORE INSERT ON metrics_1h WHEN NEW.bucket_ts=(SELECT max(bucket_ts) FROM metrics_1h) BEGIN SELECT RAISE(ABORT,'clean hour rewritten'); END;").unwrap();
    rollup_and_prune(&mut db, now).unwrap();
    db.execute(insert, (now - 7200, 25)).unwrap();
    rollup_and_prune(&mut db, now).unwrap();
    assert_eq!(
        db.query_row(
            "SELECT cpu_avg FROM metrics_1h ORDER BY bucket_ts LIMIT 1",
            [],
            |r| r.get::<_, f64>(0)
        )
        .unwrap(),
        25.
    );
}
