//! Anonymous server-side network metadata and PTR lookups.
mod providers;
mod ptr;
use super::storage::ProbeDb;
use probe_core::{loopback_test_enabled, unix_now_secs};
use providers::query_provider;
use ptr::lookup_ptr;
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::{net::IpAddr, sync::OnceLock, time::Duration};

const LOOKUP_TIMEOUT: Duration = Duration::from_secs(8);

struct SourceResult {
    source: String,
    status: String,
    payload: Value,
    error: Option<String>,
}

/// Run IP quality lookup for a server's specific IPv4 or IPv6 address and persist snapshots.
pub(crate) async fn refresh_server_ip_quality(
    db: &ProbeDb,
    server_id: &str,
    ip_version: u8,
    ip_str: &str,
) -> Result<(), String> {
    let mock_base = if loopback_test_enabled() {
        std::env::var("PERSONAL_HUB_PROBE_IP_MOCK_BASE").ok()
    } else {
        None
    };
    let ip_addr: IpAddr = ip_str
        .parse()
        .map_err(|_| "invalid IP address for lookup".to_owned())?;
    let now = unix_now_secs();

    let client = if loopback_test_enabled() {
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

    // Fixed fan-out and deterministic precedence for overlapping fields.
    let (hostname, ipapi, ipwho) = tokio::join!(
        lookup_ptr(ip_addr),
        query_provider(&client, "ipapi_is", ip_str, mock_base.as_deref()),
        query_provider(&client, "ipwho_is", ip_str, mock_base.as_deref()),
    );
    let ptr = hostname.map(|host| SourceResult {
        source: "ptr_dns".into(),
        status: "ok".into(),
        payload: json!({"ptr": host}),
        error: None,
    });

    let sid = server_id.to_owned();
    let ip_owned = ip_str.to_owned();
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
        tx.execute("UPDATE ip_quality_snapshots SET is_current=0 WHERE server_id=?1 AND ip_version=?2 AND is_current=1",params![&sid,ip_version])?;
        for r in ptr.into_iter().chain([ipapi, ipwho]) {
            let payload_json = serde_json::to_string(&r.payload)
                .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
            tx.execute(
                "INSERT INTO ip_quality_snapshots(
                    server_id, ip_version, ip, kind, source, status, is_current, checked_at, payload_json, error
                ) VALUES(?1, ?2, ?3, 'meta', ?4, ?5, 1, ?6, ?7, ?8)",
                params![&sid, ip_version, &ip_owned, &r.source, &r.status, now,
                    payload_json,
                    r.error.as_deref(),
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    })
    .await
}
