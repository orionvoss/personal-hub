//! Shared probe protocol, Linux native collectors, and allowlisted network quality probes.

pub const AGENT_VERSION: &str = match option_env!("PHUB_RELEASE_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};
pub const PROBE_PROTOCOL_VERSION: u32 = 1;

pub mod net_quality;
pub mod protocol;
pub mod public_ip;
pub mod services;
pub mod speedtest;
pub mod sysinfo;

pub use protocol::*;

/// Parse the literal address before URL normalization can expand shorthand or numeric hosts.
pub fn private_agent_addr(raw: &str) -> Option<std::net::SocketAddrV4> {
    use std::net::SocketAddrV4;

    let authority = raw.strip_prefix("http://")?;
    let authority = authority.strip_suffix('/').unwrap_or(authority);
    let addr = if authority.contains(':') {
        authority.parse::<SocketAddrV4>().ok()?
    } else {
        SocketAddrV4::new(authority.parse().ok()?, 80)
    };
    (addr.ip().is_private() && addr.port() != 0).then_some(addr)
}

/// Check whether explicit loopback test overrides are enabled.
/// Production deployments must never set this variable.
pub fn loopback_test_enabled() -> bool {
    std::env::var_os("PERSONAL_HUB_PROBE_ALLOW_LOOPBACK_TEST").is_some_and(|v| v == "1")
}

/// Validate that a test-only override URL targets a literal loopback IP address.
pub fn parse_loopback_http_url(raw: &str) -> Result<reqwest::Url, String> {
    let url = reqwest::Url::parse(raw).map_err(|_| "invalid loopback URL".to_owned())?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err("loopback URL must be http(s) without credentials or fragment".to_owned());
    }
    let host = url
        .host_str()
        .ok_or_else(|| "loopback URL missing host".to_owned())?
        .trim_matches(['[', ']']);
    let ip: std::net::IpAddr = host
        .parse()
        .map_err(|_| "loopback URL must use a literal IP address".to_owned())?;
    if !ip.is_loopback() {
        return Err("loopback URL must target 127.0.0.0/8 or ::1".to_owned());
    }
    Ok(url)
}

/// Stream an HTTP response body with a strict upper bound so oversized responses
/// never allocate unbounded RAM. Returns `(bytes, truncated)`.
pub async fn read_bounded_body(
    mut resp: reqwest::Response,
    max_bytes: usize,
) -> Result<(Vec<u8>, bool), String> {
    let mut buf = Vec::with_capacity(max_bytes.min(8192));
    let mut truncated = false;
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("read_failed: {e}"))?
    {
        if chunk.is_empty() {
            continue;
        }
        let remaining = max_bytes.saturating_sub(buf.len());
        if remaining == 0 {
            truncated = true;
            break;
        }
        if chunk.len() > remaining {
            buf.extend_from_slice(&chunk[..remaining]);
            truncated = true;
            break;
        }
        buf.extend_from_slice(&chunk);
    }
    Ok((buf, truncated))
}

/// Current Unix timestamp in seconds.
pub fn unix_now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Current Unix timestamp in milliseconds.
pub fn unix_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// Generate a URL-safe random lowercase hex identifier.
pub fn random_hex(bytes: usize) -> Result<String, String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|_| "random generator unavailable".to_owned())?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

/// Validate a finite probe server/task identifier.
pub fn valid_probe_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// Compute a deterministic stagger offset in seconds within `period_secs` from `server_id`.
pub fn stagger_offset_secs(server_id: &str, salt: &str, period_secs: u64) -> u64 {
    use sha2::{Digest, Sha256};
    if period_secs <= 1 {
        return 0;
    }
    let mut hasher = Sha256::new();
    hasher.update(server_id.as_bytes());
    hasher.update([0]);
    hasher.update(salt.as_bytes());
    let digest = hasher.finalize();
    let num = u64::from_le_bytes(digest[..8].try_into().unwrap());
    num % period_secs
}
