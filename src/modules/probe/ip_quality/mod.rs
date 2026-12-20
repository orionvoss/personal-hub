//! Server-side IP attribute, PTR reverse DNS, and multi-database risk quality lookup.
//!
//! - Always runs on the main server only; third-party API keys NEVER leave the main server.
//! - Keeps each database's raw score, scale, risk level, and flags separate (never averaged).
//! - Explicitly distinguishes ok / not_configured / quota_exceeded / failed / unsupported.
//! - Invalidates previous IP snapshots when a server's public IP changes.

mod providers;
mod ptr;

pub(crate) use providers::{IP_PROVIDERS, is_valid_key_provider, validate_provider_api_key};
use providers::{provider_matches_scope, query_provider};
use ptr::lookup_ptr;

use super::{secrets::ProbeSecrets, storage::ProbeDb};
use probe_core::{loopback_test_enabled, unix_now_secs};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    net::IpAddr,
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio::{sync::Semaphore, task::JoinSet};

const LOOKUP_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_IP_CONCURRENCY: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IpRefreshScope {
    All,
    RiskOnly,
    MetaOnly,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct SourceResult {
    pub(crate) source: String,
    pub(crate) kind: String,
    pub(crate) status: String, // ok | not_configured | quota_exceeded | failed | unsupported
    pub(crate) score: Option<i64>,
    pub(crate) score_scale: Option<String>,
    pub(crate) risk_level: Option<String>,
    pub(crate) payload: Value,
    pub(crate) error: Option<String>,
}

/// Run IP quality lookup for a server's specific IPv4 or IPv6 address and persist snapshots.
pub(crate) async fn refresh_server_ip_quality(
    db: &ProbeDb,
    secrets: Option<&ProbeSecrets>,
    server_id: &str,
    ip_version: u8,
    ip_str: &str,
    scope: IpRefreshScope,
) -> Result<Vec<SourceResult>, String> {
    let mock_base = if loopback_test_enabled() {
        std::env::var("PERSONAL_HUB_PROBE_IP_MOCK_BASE").ok()
    } else {
        None
    };
    refresh_server_ip_quality_inner(
        db,
        secrets,
        server_id,
        ip_version,
        ip_str,
        scope,
        mock_base.as_deref(),
    )
    .await
}

async fn refresh_server_ip_quality_inner(
    db: &ProbeDb,
    secrets: Option<&ProbeSecrets>,
    server_id: &str,
    ip_version: u8,
    ip_str: &str,
    scope: IpRefreshScope,
    mock_base: Option<&str>,
) -> Result<Vec<SourceResult>, String> {
    let ip_addr: IpAddr = ip_str
        .parse()
        .map_err(|_| "invalid IP address for lookup".to_owned())?;
    let now = unix_now_secs();

    let needed_providers: HashSet<&'static str> = IP_PROVIDERS
        .iter()
        .filter(|def| provider_matches_scope(def, scope))
        .map(|def| def.id)
        .collect();

    // Load encrypted keys from probe DB (never sent to remote agents).
    let stored_keys: Vec<(String, String)> = db
        .call("load encrypted ip api keys", |conn| {
            let mut stmt = conn.prepare("SELECT provider, encrypted_value FROM probe_api_keys")?;
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
        .await?;

    let mut decrypted = HashMap::new();
    let mut key_errors = HashMap::new();
    for (prov, enc) in stored_keys {
        if !needed_providers.contains(prov.as_str()) {
            continue;
        }
        match secrets {
            Some(s) => match s.open(&prov, &enc) {
                Ok(plain) => {
                    decrypted.insert(prov, plain.as_str().to_owned());
                }
                Err(_) => {
                    key_errors.insert(
                        prov,
                        "已保存的 API Key 与当前 .probe.key 不匹配，请恢复原 .probe.key 或重新保存"
                            .to_owned(),
                    );
                }
            },
            None => {
                key_errors.insert(
                    prov,
                    "探针密钥 .probe.key 异常，无法读取已加密 API Key".to_owned(),
                );
            }
        }
    }

    let client = if loopback_test_enabled() || mock_base.is_some() {
        reqwest::Client::builder()
            .timeout(LOOKUP_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .user_agent("personal-hub-probe/0.1")
            .build()
            .map_err(|e| format!("ip lookup client error: {e}"))?
    } else {
        static SHARED_IP_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
        if let Some(c) = SHARED_IP_CLIENT.get() {
            c.clone()
        } else {
            let built = reqwest::Client::builder()
                .timeout(LOOKUP_TIMEOUT)
                .redirect(reqwest::redirect::Policy::none())
                .pool_idle_timeout(Duration::from_secs(30))
                .pool_max_idle_per_host(2)
                .user_agent("personal-hub-probe/0.1")
                .build()
                .map_err(|e| format!("ip lookup client error: {e}"))?;
            SHARED_IP_CLIENT.get_or_init(|| built).clone()
        }
    };

    let want_meta = matches!(scope, IpRefreshScope::All | IpRefreshScope::MetaOnly);
    let sem = Arc::new(Semaphore::new(MAX_IP_CONCURRENCY));
    let mut join_set: JoinSet<(usize, SourceResult)> = JoinSet::new();
    let mut ordered_results: Vec<Option<SourceResult>> = Vec::with_capacity(IP_PROVIDERS.len() + 1);

    if want_meta {
        let slot = ordered_results.len();
        ordered_results.push(None);
        let sem = Arc::clone(&sem);
        join_set.spawn(async move {
            let _permit = sem.acquire_owned().await.ok();
            let ptr = lookup_ptr(ip_addr).await;
            let res = if let Some(hostname) = ptr {
                SourceResult {
                    source: "ptr_dns".to_owned(),
                    kind: "meta".to_owned(),
                    status: "ok".to_owned(),
                    score: None,
                    score_scale: None,
                    risk_level: None,
                    payload: json!({"ptr": hostname}),
                    error: None,
                }
            } else {
                SourceResult {
                    source: "ptr_dns".to_owned(),
                    kind: "meta".to_owned(),
                    status: if loopback_test_enabled() {
                        "unsupported"
                    } else {
                        "failed"
                    }
                    .to_owned(),
                    score: None,
                    score_scale: None,
                    risk_level: None,
                    payload: json!({}),
                    error: Some("无 PTR 记录或解析超时".to_owned()),
                }
            };
            (slot, res)
        });
    }

    let mock_base_owned = mock_base.map(str::to_owned);
    for def in IP_PROVIDERS {
        if !provider_matches_scope(def, scope) {
            continue;
        }
        let slot = ordered_results.len();
        if let Some(err_msg) = key_errors.get(def.id)
            && def.requires_key
        {
            ordered_results.push(Some(SourceResult {
                source: def.id.to_owned(),
                kind: def.kind.to_owned(),
                status: "failed".to_owned(),
                score: None,
                score_scale: def.score_scale.map(str::to_owned),
                risk_level: None,
                payload: json!({}),
                error: Some(err_msg.clone()),
            }));
            continue;
        }
        let key = decrypted.get(def.id).cloned();
        if def.requires_key && key.is_none() && mock_base_owned.is_none() {
            ordered_results.push(Some(SourceResult {
                source: def.id.to_owned(),
                kind: def.kind.to_owned(),
                status: "not_configured".to_owned(),
                score: None,
                score_scale: def.score_scale.map(str::to_owned),
                risk_level: None,
                payload: json!({}),
                error: Some("未配置 API Key".to_owned()),
            }));
            continue;
        }
        ordered_results.push(None);
        let sem = Arc::clone(&sem);
        let client = client.clone();
        let ip_owned = ip_str.to_owned();
        let mock_owned = mock_base_owned.clone();
        join_set.spawn(async move {
            let _permit = sem.acquire_owned().await.ok();
            let res = query_provider(&client, def, &ip_owned, key, mock_owned.as_deref()).await;
            (slot, res)
        });
    }

    while let Some(joined) = join_set.join_next().await {
        if let Ok((slot, res)) = joined
            && slot < ordered_results.len()
        {
            ordered_results[slot] = Some(res);
        }
    }
    let results: Vec<SourceResult> = ordered_results.into_iter().flatten().collect();

    // Persist atomically: clear is_current ONLY for the refreshed scope kind(s)
    // and insert fresh rows while preserving historical records and untouched kinds.
    let sid = server_id.to_owned();
    let ip_owned = ip_str.to_owned();
    let to_save = results.clone();
    db.call("save ip quality snapshots", move |conn| {
        let tx = conn.transaction()?;
        let current_ip: Option<String> = if ip_version == 6 {
            tx.query_row("SELECT ipv6 FROM servers WHERE id=?1", [&sid], |r| r.get(0))
                .optional()?
                .flatten()
        } else {
            tx.query_row("SELECT ipv4 FROM servers WHERE id=?1", [&sid], |r| r.get(0))
                .optional()?
                .flatten()
        };
        if current_ip.as_deref() != Some(ip_owned.as_str()) {
            return Ok(());
        }
        match scope {
            IpRefreshScope::All => {
                tx.execute(
                    "UPDATE ip_quality_snapshots SET is_current=0 WHERE server_id=?1 AND ip_version=?2 AND is_current=1",
                    params![&sid, ip_version as i64],
                )?;
            }
            IpRefreshScope::RiskOnly => {
                tx.execute(
                    "UPDATE ip_quality_snapshots SET is_current=0 WHERE server_id=?1 AND ip_version=?2 AND kind='risk' AND is_current=1",
                    params![&sid, ip_version as i64],
                )?;
            }
            IpRefreshScope::MetaOnly => {
                tx.execute(
                    "UPDATE ip_quality_snapshots SET is_current=0 WHERE server_id=?1 AND ip_version=?2 AND kind='meta' AND is_current=1",
                    params![&sid, ip_version as i64],
                )?;
            }
        }
        for r in &to_save {
            let payload_json = serde_json::to_string(&r.payload)
                .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
            tx.execute(
                "INSERT INTO ip_quality_snapshots(
                    server_id, ip_version, ip, kind, source, status, score, score_scale,
                    risk_level, is_current, checked_at, payload_json, error
                ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 1, ?10, ?11, ?12)",
                params![
                    &sid,
                    ip_version as i64,
                    &ip_owned,
                    &r.kind,
                    &r.source,
                    &r.status,
                    r.score,
                    r.score_scale.as_deref(),
                    r.risk_level.as_deref(),
                    now,
                    payload_json,
                    r.error.as_deref(),
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    })
    .await?;

    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    };

    #[tokio::test]
    async fn ip_refresh_scope_queries_only_requested_kind_and_preserves_untouched_rows() {
        let dir = tempfile::tempdir().unwrap();
        let db = ProbeDb::open(dir.path().join("probe.sqlite3"))
            .await
            .unwrap();
        db.call("seed server for scope test", |conn| {
            conn.execute(
                "INSERT INTO servers(id, name, ipv4, is_local, enabled, created_at, updated_at)
                 VALUES('s1', 'test', '203.0.113.9', 0, 1, 1, 1)",
                [],
            )
        })
        .await
        .unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let hits = Arc::new(Mutex::new(Vec::<String>::new()));
        let hits_srv = Arc::clone(&hits);

        let srv = std::thread::spawn(move || {
            while !stop_flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let mut reader = BufReader::new(stream.try_clone().unwrap());
                        let mut first = String::new();
                        if reader.read_line(&mut first).is_ok() {
                            let path = first.split_whitespace().nth(1).unwrap_or("");
                            if let Some(rest) = path.strip_prefix("/ip/")
                                && let Some((prov, _)) = rest.split_once('/')
                            {
                                hits_srv.lock().unwrap().push(prov.to_owned());
                            }
                            let body = r#"{"success":true,"country_code":"HK","is_datacenter":true,"data":{"abuseConfidenceScore":10}}"#;
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                                body.len()
                            );
                            let _ = stream.write_all(resp.as_bytes());
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        let base = format!("http://{addr}");
        let meta_ids: std::collections::BTreeSet<&str> = IP_PROVIDERS
            .iter()
            .filter(|p| p.kind == "meta")
            .map(|p| p.id)
            .collect();
        let risk_ids: std::collections::BTreeSet<&str> = IP_PROVIDERS
            .iter()
            .filter(|p| p.kind == "risk")
            .map(|p| p.id)
            .collect();

        refresh_server_ip_quality_inner(
            &db,
            None,
            "s1",
            4,
            "203.0.113.9",
            IpRefreshScope::All,
            Some(&base),
        )
        .await
        .unwrap();
        let meta_ts_before: i64 = db
            .call("read meta ts", |conn| {
                conn.query_row(
                    "SELECT MAX(checked_at) FROM ip_quality_snapshots WHERE server_id='s1' AND kind='meta' AND is_current=1",
                    [],
                    |r| r.get(0),
                )
            })
            .await
            .unwrap();
        hits.lock().unwrap().clear();

        db.call("backdate meta ts", |conn| {
            conn.execute(
                "UPDATE ip_quality_snapshots SET checked_at=1000 WHERE server_id='s1' AND kind='meta'",
                [],
            )
        })
        .await
        .unwrap();
        assert!(meta_ts_before > 1000);

        refresh_server_ip_quality_inner(
            &db,
            None,
            "s1",
            4,
            "203.0.113.9",
            IpRefreshScope::RiskOnly,
            Some(&base),
        )
        .await
        .unwrap();
        {
            let recorded: std::collections::BTreeSet<String> =
                hits.lock().unwrap().drain(..).collect();
            assert!(!recorded.is_empty());
            for id in &recorded {
                assert!(risk_ids.contains(id.as_str()), "unexpected meta hit: {id}");
            }
        }
        let meta_ts_after_risk: i64 = db
            .call("read meta ts after risk", |conn| {
                conn.query_row(
                    "SELECT MAX(checked_at) FROM ip_quality_snapshots WHERE server_id='s1' AND kind='meta' AND is_current=1",
                    [],
                    |r| r.get(0),
                )
            })
            .await
            .unwrap();
        assert_eq!(meta_ts_after_risk, 1000);

        db.call("backdate risk ts", |conn| {
            conn.execute(
                "UPDATE ip_quality_snapshots SET checked_at=2000 WHERE server_id='s1' AND kind='risk'",
                [],
            )
        })
        .await
        .unwrap();
        refresh_server_ip_quality_inner(
            &db,
            None,
            "s1",
            4,
            "203.0.113.9",
            IpRefreshScope::MetaOnly,
            Some(&base),
        )
        .await
        .unwrap();
        {
            let recorded: std::collections::BTreeSet<String> =
                hits.lock().unwrap().drain(..).collect();
            assert!(!recorded.is_empty());
            for id in &recorded {
                assert!(meta_ids.contains(id.as_str()), "unexpected risk hit: {id}");
            }
        }
        let risk_ts_after_meta: i64 = db
            .call("read risk ts after meta", |conn| {
                conn.query_row(
                    "SELECT MAX(checked_at) FROM ip_quality_snapshots WHERE server_id='s1' AND kind='risk' AND is_current=1",
                    [],
                    |r| r.get(0),
                )
            })
            .await
            .unwrap();
        assert_eq!(risk_ts_after_meta, 2000);

        stop.store(true, Ordering::Relaxed);
        let _ = srv.join();
        let _ = Arc::new(db).close().await;
    }
}
