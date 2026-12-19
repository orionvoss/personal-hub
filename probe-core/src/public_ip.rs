//! Separate IPv4 and IPv6 public IP discovery using controlled endpoints.

use crate::{
    loopback_test_enabled, parse_loopback_http_url, protocol::PublicIpObservation,
    read_bounded_body,
};
use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    time::Duration,
};

const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_BODY: usize = 4096;

const IPV4_ENDPOINTS: &[&str] = &["https://api.ipify.org", "https://1.1.1.1/cdn-cgi/trace"];

const IPV6_ENDPOINTS: &[&str] = &[
    "https://api64.ipify.org",
    "https://[2606:4700:4700::1111]/cdn-cgi/trace",
];

fn parse_ip_response(body: &str, expect_v6: bool) -> Option<String> {
    let trimmed = body.trim();
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        return match (ip, expect_v6) {
            (IpAddr::V4(v4), false) if !v4.is_unspecified() => Some(v4.to_string()),
            (IpAddr::V6(v6), true) if !v6.is_unspecified() => Some(v6.to_string()),
            _ => None,
        };
    }
    // Parse Cloudflare /cdn-cgi/trace format (`ip=...`).
    for line in trimmed.lines() {
        if let Some(val) = line.strip_prefix("ip=")
            && let Ok(ip) = val.trim().parse::<IpAddr>()
        {
            return match (ip, expect_v6) {
                (IpAddr::V4(v4), false) if !v4.is_unspecified() => Some(v4.to_string()),
                (IpAddr::V6(v6), true) if !v6.is_unspecified() => Some(v6.to_string()),
                _ => None,
            };
        }
    }
    None
}

fn build_client(bind_v6: bool) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .timeout(TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("personal-hub-probe/0.1");
    if loopback_test_enabled() {
        builder = builder.no_proxy();
    } else {
        builder = if bind_v6 {
            builder.local_address(IpAddr::V6(Ipv6Addr::UNSPECIFIED))
        } else {
            builder.local_address(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
        };
    }
    builder
        .build()
        .map_err(|e| format!("http client error: {e}"))
}

async fn query_family(endpoints: &[String], expect_v6: bool) -> (Option<String>, Option<String>) {
    let client = match build_client(expect_v6) {
        Ok(c) => c,
        Err(e) => return (None, Some(e)),
    };
    let mut last_err = None;
    for url in endpoints {
        let resp = match client.get(url).send().await {
            Ok(r) => r,
            Err(err) => {
                last_err = Some(if err.is_timeout() {
                    "timeout".to_owned()
                } else {
                    "connect_failed".to_owned()
                });
                continue;
            }
        };
        if !resp.status().is_success() {
            last_err = Some(format!("http_{}", resp.status().as_u16()));
            continue;
        }
        let Ok((bytes, _truncated)) = read_bounded_body(resp, MAX_BODY).await else {
            last_err = Some("read_failed".to_owned());
            continue;
        };
        let Ok(text) = std::str::from_utf8(&bytes) else {
            last_err = Some("invalid_utf8".to_owned());
            continue;
        };
        if let Some(ip) = parse_ip_response(text, expect_v6) {
            return (Some(ip), None);
        }
        last_err = Some("unrecognized_ip_payload".to_owned());
    }
    (None, last_err.or_else(|| Some("unavailable".to_owned())))
}

pub async fn detect_public_ips() -> PublicIpObservation {
    let (v4_urls, v6_urls) = if loopback_test_enabled() {
        let v4 = std::env::var("PERSONAL_HUB_PROBE_PUBLIC_IPV4_URL")
            .ok()
            .and_then(|u| parse_loopback_http_url(&u).ok())
            .map(|u| vec![u.to_string()])
            .unwrap_or_default();
        let v6 = std::env::var("PERSONAL_HUB_PROBE_PUBLIC_IPV6_URL")
            .ok()
            .and_then(|u| parse_loopback_http_url(&u).ok())
            .map(|u| vec![u.to_string()])
            .unwrap_or_default();
        (v4, v6)
    } else {
        (
            IPV4_ENDPOINTS.iter().map(|s| (*s).to_owned()).collect(),
            IPV6_ENDPOINTS.iter().map(|s| (*s).to_owned()).collect(),
        )
    };

    let (ipv4, ipv4_error) = if v4_urls.is_empty() {
        (None, Some("not_configured".to_owned()))
    } else {
        query_family(&v4_urls, false).await
    };
    let (ipv6, ipv6_error) = if v6_urls.is_empty() {
        (None, Some("not_configured".to_owned()))
    } else {
        query_family(&v6_urls, true).await
    };

    PublicIpObservation {
        ipv4,
        ipv6,
        ipv4_error,
        ipv6_error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_and_trace_ips_strictly_by_family() {
        assert_eq!(
            parse_ip_response("203.0.113.10\n", false),
            Some("203.0.113.10".to_owned())
        );
        assert_eq!(parse_ip_response("203.0.113.10\n", true), None);
        assert_eq!(
            parse_ip_response("fl=123\nip=2001:db8::1\nloc=HK\n", true),
            Some("2001:db8::1".to_owned())
        );
        assert_eq!(parse_ip_response("ip=2001:db8::1", false), None);
        assert_eq!(parse_ip_response("<html>error</html>", false), None);
    }
}
