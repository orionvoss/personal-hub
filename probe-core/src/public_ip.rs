//! Separate IPv4 and IPv6 public IP discovery using controlled endpoints.

use crate::{
    loopback_test_enabled, parse_loopback_http_url, protocol::PublicIpObservation,
    read_bounded_body,
};
use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    sync::OnceLock,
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
    let raw = body
        .lines()
        .find_map(|s| s.strip_prefix("ip="))
        .unwrap_or(body);
    let ip = raw.trim().parse::<IpAddr>().ok()?;
    valid_exit(ip, expect_v6).then(|| ip.to_string())
}

pub fn valid_exit(ip: IpAddr, expect_v6: bool) -> bool {
    match ip {
        IpAddr::V6(v6) => expect_v6 && v6.segments()[0] & 0xe000 == 0x2000,
        IpAddr::V4(v4) => {
            !expect_v6
                && !v4.is_unspecified()
                && !v4.is_private()
                && !v4.is_loopback()
                && !v4.is_link_local()
                && !v4.is_multicast()
                && !v4.is_broadcast()
        }
    }
}

struct FamilyResolver(bool);

impl reqwest::dns::Resolve for FamilyResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let v6 = self.0;
        Box::pin(async move {
            let mut addrs = tokio::net::lookup_host((name.as_str().to_owned(), 0))
                .await
                .map_err(|_| "dns_failed")?
                .filter(move |a| a.is_ipv6() == v6 && a.ip().to_canonical().is_ipv6() == v6)
                .peekable();
            if addrs.peek().is_none() {
                return Err(if v6 { "dns_no_aaaa" } else { "dns_no_a" }.into());
            }
            Ok(Box::new(addrs) as reqwest::dns::Addrs)
        })
    }
}

// Only for the fixed direct probes. A proxy would measure its own exit and
// could reach the destination over another family. Preserve Host/SNI and TLS.
pub(crate) fn shared_family_client(v6: bool) -> Result<&'static reqwest::Client, String> {
    static V4_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    static V6_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    let slot = if v6 { &V6_CLIENT } else { &V4_CLIENT };
    if let Some(client) = slot.get() {
        return Ok(client);
    }
    let client = build_family_client(v6, None, "personal-hub-probe/0.1")?;
    Ok(slot.get_or_init(|| client))
}

fn build_family_client(
    v6: bool,
    timeout: Option<Duration>,
    ua: &str,
) -> Result<reqwest::Client, String> {
    let local = if v6 {
        IpAddr::V6(Ipv6Addr::UNSPECIFIED)
    } else {
        IpAddr::V4(Ipv4Addr::UNSPECIFIED)
    };
    let mut builder = reqwest::Client::builder()
        .no_proxy()
        .dns_resolver(std::sync::Arc::new(FamilyResolver(v6)))
        .local_address(local)
        .redirect(reqwest::redirect::Policy::none())
        .pool_idle_timeout(Duration::from_secs(30))
        .pool_max_idle_per_host(2)
        .user_agent(ua);
    if let Some(t) = timeout {
        builder = builder.timeout(t);
    }
    builder.build().map_err(|_| "client_init".to_owned())
}

#[cfg(test)]
pub(crate) fn family_client(
    v6: bool,
    timeout: Duration,
    ua: &str,
) -> Result<reqwest::Client, String> {
    build_family_client(v6, Some(timeout), ua)
}

pub(crate) fn request_error(e: reqwest::Error) -> String {
    use std::error::Error;
    if e.is_timeout() {
        return "timeout".into();
    }
    let mut cause = e.source();
    while let Some(err) = cause {
        if let Some(io) = err.downcast_ref::<std::io::Error>() {
            match io.kind() {
                std::io::ErrorKind::NetworkUnreachable | std::io::ErrorKind::HostUnreachable => {
                    return "no_route".into();
                }
                std::io::ErrorKind::AddrNotAvailable => return "source_unavailable".into(),
                std::io::ErrorKind::ConnectionRefused => return "refused".into(),
                std::io::ErrorKind::PermissionDenied => return "permission_denied".into(),
                _ => {}
            }
        }
        let msg = err.to_string().to_ascii_lowercase();
        for code in [
            "dns_no_aaaa",
            "dns_no_a",
            "dns_failed",
            "certificate",
            "tls",
            "ssl",
        ] {
            if msg.contains(code) {
                return code.to_owned();
            }
        }
        cause = err.source();
    }
    "connect_failed".into()
}

fn global_addresses(lines: &str) -> Vec<Ipv6Addr> {
    lines
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let ip = Ipv6Addr::from(u128::from_str_radix(fields.next()?, 16).ok()?);
            let flags = u32::from_str_radix(fields.nth(3)?, 16).ok()?;
            // 2000::/3, skip DADFAILED, deprecated and tentative addresses.
            (ip.segments()[0] & 0xe000 == 0x2000 && flags & 0x68 == 0).then_some(ip)
        })
        .collect()
}

fn route_source(target: std::net::SocketAddr) -> std::io::Result<IpAddr> {
    let socket = std::net::UdpSocket::bind(if target.is_ipv6() {
        "[::]:0"
    } else {
        "0.0.0.0:0"
    })?;
    socket.connect(target)?;
    Ok(socket.local_addr()?.ip())
}

async fn query_endpoint(client: &reqwest::Client, url: &str, v6: bool) -> Result<String, String> {
    let resp = client
        .get(url)
        .timeout(TIMEOUT)
        .header(reqwest::header::USER_AGENT, "personal-hub-probe/0.1")
        .send()
        .await
        .map_err(request_error)?;
    if !resp.remote_addr().is_some_and(|peer| peer.is_ipv6() == v6) {
        return Err("wrong_peer_family".into());
    }
    if !resp.status().is_success() {
        return Err(format!("http_{}", resp.status().as_u16()));
    }
    let (bytes, _) = read_bounded_body(resp, MAX_BODY)
        .await
        .map_err(|_| "read_failed")?;
    let text = std::str::from_utf8(&bytes).map_err(|_| "invalid_utf8")?;
    parse_ip_response(text, v6).ok_or_else(|| "invalid_ip_or_family".into())
}

async fn query_family(endpoints: &[String], v6: bool) -> (Option<String>, Option<String>) {
    let client = match shared_family_client(v6) {
        Ok(c) => c,
        Err(e) => return (None, Some(e)),
    };
    let mut errors = Vec::new();
    for url in endpoints {
        match query_endpoint(client, url, v6).await {
            Ok(ip) => return (Some(ip), None),
            Err(reason) => errors.push(reason),
        }
    }
    (None, Some(errors.join(" / ")))
}

fn ipv6_unconfigured(local: Option<&[Ipv6Addr]>, route: &std::io::Result<IpAddr>) -> bool {
    if local.is_some_and(|ips| !ips.is_empty()) {
        return false;
    }
    matches!(route, Err(e) if e.raw_os_error()==Some(97) // Linux EAFNOSUPPORT
        || (e.kind()==std::io::ErrorKind::NetworkUnreachable && local.is_some()))
}

fn ipv6_capability() -> (Option<Vec<Ipv6Addr>>, Option<Ipv6Addr>, bool) {
    let local_ipv6 = std::fs::read_to_string("/proc/net/if_inet6")
        .ok()
        .map(|raw| global_addresses(&raw));
    // Kernel route lookup accounts for policy routing and multiple source addresses.
    let route = route_source("[2606:4700:4700::1111]:443".parse().unwrap());
    let no_v6 = ipv6_unconfigured(local_ipv6.as_deref(), &route);
    let source = match route {
        Ok(IpAddr::V6(ip)) => Some(ip),
        _ => None,
    };
    (local_ipv6, source, no_v6)
}

// Consult kernel state each round without sending packets.
pub(crate) fn skip_ipv6() -> bool {
    !loopback_test_enabled() && ipv6_capability().2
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

    let mut local_ipv6 = None;
    let mut ipv6_source = None;
    let mut no_v4 = false;
    let mut no_v6 = false;
    if !loopback_test_enabled() {
        (local_ipv6, ipv6_source, no_v6) = ipv6_capability();
        no_v4 = route_source("1.1.1.1:443".parse().unwrap()).is_err_and(|e| {
            e.kind() == std::io::ErrorKind::NetworkUnreachable || e.raw_os_error() == Some(97)
        }) && std::fs::read_to_string("/proc/net/fib_trie").is_ok_and(|s| {
            !s.lines().zip(s.lines().skip(1)).any(|(addr, kind)| {
                kind.contains("/32 host LOCAL")
                    && addr
                        .split_whitespace()
                        .last()
                        .and_then(|v| v.parse::<Ipv4Addr>().ok())
                        .is_some_and(|ip| {
                            !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified()
                        })
            })
        });
    }
    let ((ipv4, ipv4_error), (ipv6, ipv6_error)) = tokio::join!(
        async {
            if no_v4 || v4_urls.is_empty() {
                (None, Some("not_configured".to_owned()))
            } else {
                query_family(&v4_urls, false).await
            }
        },
        async {
            if no_v6 || v6_urls.is_empty() {
                (None, Some("not_configured".to_owned()))
            } else {
                query_family(&v6_urls, true).await
            }
        }
    );

    PublicIpObservation {
        ipv4,
        ipv6,
        ipv4_error,
        ipv6_error,
        local_ipv6,
        ipv6_source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interface_scope_and_source_selection() {
        let rows = "00000000000000000000000000000001 01 80 10 80 lo
fe800000000000000000000000000001 02 40 20 80 eth0
20010db8000000000000000000000003 02 40 00 40 eth0
20010db8000000000000000000000004 02 40 00 08 eth0";
        assert!(global_addresses("").is_empty());
        assert!(global_addresses(rows).is_empty());
        let rows = format!(
            "{rows}
20010db8000000000000000000000001 02 40 00 80 eth0
20010db8000000000000000000000002 02 40 00 81 eth0"
        );
        let addresses = global_addresses(&rows);
        assert_eq!(addresses.len(), 2);
        let no_route = Err(std::io::Error::from(std::io::ErrorKind::NetworkUnreachable));
        assert!(ipv6_unconfigured(Some(&[]), &no_route));
        assert!(!ipv6_unconfigured(Some(&addresses), &no_route));
        assert!(!ipv6_unconfigured(None, &no_route));
        assert_eq!(parse_ip_response("::ffff:192.0.2.8", true), None);
        assert_eq!(
            route_source("[::1]:443".parse().unwrap()).unwrap(),
            IpAddr::V6(Ipv6Addr::LOCALHOST)
        );
    }

    #[tokio::test]
    async fn ipv6_peer_fallback_and_wrong_family() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("[::1]:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let peer = std::thread::spawn(move || {
            for body in ["192.0.2.10", "ip=2001:db8::2", "192.0.2.11"] {
                let (mut stream, peer) = listener.accept().unwrap();
                assert!(peer.is_ipv6());
                let mut buf = [0; 1024];
                assert!(stream.read(&mut buf).unwrap() > 0);
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        assert_eq!(
            query_family(&[url.clone(), url.clone()], true).await,
            (Some("2001:db8::2".into()), None)
        );
        assert_eq!(
            query_family(&[url], true).await,
            (None, Some("invalid_ip_or_family".into()))
        );
        peer.join().unwrap();
    }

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
