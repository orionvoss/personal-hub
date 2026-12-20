//! Controlled, low-frequency China Telecom/Unicom/Mobile TCPing network quality probes.

use crate::loopback_test_enabled;
use crate::protocol::{NetQualityRound, NetQualitySample, NetSampleStatus};
use crate::sysinfo::round2;
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{net::TcpStream, sync::Semaphore, sync::watch};

const CONNECT_TIMEOUT: Duration = Duration::from_millis(2500);
const PROBE_INTERVAL: Duration = Duration::from_millis(250);
const MAX_CONCURRENCY: usize = 9;

#[derive(Debug, Clone, Copy)]
pub struct NetTargetDef {
    pub id: &'static str,
    pub label: &'static str,
    pub carrier: &'static str, // telecom | unicom | mobile
    pub region: &'static str,  // bj | sh | gd
    pub ip_version: u8,
    pub addr: &'static str,
    pub default_enabled: bool,
}

impl NetTargetDef {
    pub fn sample_id(&self) -> &'static str {
        match self.id {
            "ct-sh" => "ct-sh-v2",
            "cm-sh" => "cm-sh-v2",
            id => id,
        }
    }
}

/// Static allowlist of Beijing/Shanghai/Guangdong targets for Telecom, Unicom, and Mobile.
/// Probes are always initiated FROM the VPS to these ports using non-root TCP connect.
pub const NET_TARGETS: &[NetTargetDef] = &[
    NetTargetDef {
        id: "ct-bj",
        label: "北京电信",
        carrier: "telecom",
        region: "bj",
        ip_version: 4,
        addr: "49.7.37.74:80",
        default_enabled: true,
    },
    NetTargetDef {
        id: "ct-sh",
        label: "上海电信",
        carrier: "telecom",
        region: "sh",
        ip_version: 4,
        addr: "101.226.101.195:443",
        default_enabled: true,
    },
    NetTargetDef {
        id: "ct-gd",
        label: "广东电信",
        carrier: "telecom",
        region: "gd",
        ip_version: 4,
        addr: "183.47.126.35:80",
        default_enabled: true,
    },
    NetTargetDef {
        id: "cu-bj",
        label: "北京联通",
        carrier: "unicom",
        region: "bj",
        ip_version: 4,
        addr: "111.206.209.44:80",
        default_enabled: true,
    },
    NetTargetDef {
        id: "cu-sh",
        label: "上海联通",
        carrier: "unicom",
        region: "sh",
        ip_version: 4,
        addr: "140.207.122.197:80",
        default_enabled: true,
    },
    NetTargetDef {
        id: "cu-gd",
        label: "广东联通",
        carrier: "unicom",
        region: "gd",
        ip_version: 4,
        addr: "157.148.58.29:80",
        default_enabled: true,
    },
    NetTargetDef {
        id: "cm-bj",
        label: "北京移动",
        carrier: "mobile",
        region: "bj",
        ip_version: 4,
        addr: "112.34.111.194:80",
        default_enabled: true,
    },
    NetTargetDef {
        id: "cm-sh",
        label: "上海移动",
        carrier: "mobile",
        region: "sh",
        ip_version: 4,
        addr: "117.185.117.109:80",
        default_enabled: true,
    },
    NetTargetDef {
        id: "cm-gd",
        label: "广东移动",
        carrier: "mobile",
        region: "gd",
        ip_version: 4,
        addr: "120.233.18.250:80",
        default_enabled: true,
    },
    // Optional IPv6 targets (disabled by default until explicitly enabled in settings).
    NetTargetDef {
        id: "ct-bj-v6",
        label: "北京电信 IPv6",
        carrier: "telecom",
        region: "bj",
        ip_version: 6,
        addr: "[2400:89c0:1053:3::69]:80",
        default_enabled: false,
    },
    NetTargetDef {
        id: "ct-sh-v6",
        label: "上海电信 IPv6",
        carrier: "telecom",
        region: "sh",
        ip_version: 6,
        addr: "[240e:e1:aa00:4000::24]:80",
        default_enabled: false,
    },
    NetTargetDef {
        id: "cu-bj-v6",
        label: "北京联通 IPv6",
        carrier: "unicom",
        region: "bj",
        ip_version: 6,
        addr: "[2400:89c0:1013:3::54]:80",
        default_enabled: false,
    },
    NetTargetDef {
        id: "cu-sh-v6",
        label: "上海联通 IPv6",
        carrier: "unicom",
        region: "sh",
        ip_version: 6,
        addr: "[2408:80f1:21:5003::a]:80",
        default_enabled: false,
    },
    NetTargetDef {
        id: "cm-bj-v6",
        label: "北京移动 IPv6",
        carrier: "mobile",
        region: "bj",
        ip_version: 6,
        addr: "[2409:8c00:8421:1303::55]:80",
        default_enabled: false,
    },
    NetTargetDef {
        id: "cm-sh-v6",
        label: "上海移动 IPv6",
        carrier: "mobile",
        region: "sh",
        ip_version: 6,
        addr: "[2409:8c1e:75b0:3003::26]:80",
        default_enabled: false,
    },
];

pub fn default_enabled_target_ids() -> Vec<String> {
    NET_TARGETS
        .iter()
        .filter(|t| t.default_enabled)
        .map(|t| t.id.to_owned())
        .collect()
}

pub fn is_valid_target_id(id: &str) -> bool {
    NET_TARGETS.iter().any(|t| t.id == id)
}

#[derive(Debug, Clone)]
pub struct ResolvedTarget {
    pub id: String,
    pub carrier: String,
    pub region: String,
    pub ip_version: u8,
    pub addr: SocketAddr,
}

#[derive(Debug, Deserialize)]
struct OverrideTarget {
    id: String,
    carrier: String,
    region: String,
    ip_version: u8,
    addr: String,
}

fn load_loopback_overrides() -> Option<Vec<ResolvedTarget>> {
    if !loopback_test_enabled() {
        return None;
    }
    let raw = std::env::var("PERSONAL_HUB_PROBE_NET_TARGETS_JSON").ok()?;
    let parsed: Vec<OverrideTarget> = serde_json::from_str(&raw).ok()?;
    let mut out = Vec::new();
    for item in parsed {
        let Ok(addr) = item.addr.parse::<SocketAddr>() else {
            continue;
        };
        if !addr.ip().is_loopback() {
            continue;
        }
        out.push(ResolvedTarget {
            id: item.id,
            carrier: item.carrier,
            region: item.region,
            ip_version: item.ip_version,
            addr,
        });
    }
    Some(out)
}

fn resolve_targets(enabled_ids: &[String]) -> Vec<ResolvedTarget> {
    if let Some(overrides) = load_loopback_overrides() {
        return overrides;
    }
    let mut out = configured_targets(enabled_ids);
    if out.iter().any(|t| t.ip_version == 6) && crate::public_ip::skip_ipv6() {
        out.retain(|t| t.ip_version != 6);
    }
    out
}

fn configured_targets(enabled_ids: &[String]) -> Vec<ResolvedTarget> {
    let allowed: BTreeSet<&str> = enabled_ids.iter().map(String::as_str).collect();
    let mut out = Vec::new();
    for def in NET_TARGETS {
        if !allowed.contains(def.id) {
            continue;
        }
        if let Ok(addr) = def.addr.parse::<SocketAddr>() {
            out.push(ResolvedTarget {
                id: def.sample_id().to_owned(),
                carrier: def.carrier.to_owned(),
                region: def.region.to_owned(),
                ip_version: def.ip_version,
                addr,
            });
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct RttStats {
    pub received: u32,
    pub loss_pct: f64,
    pub min_ms: Option<f64>,
    pub avg_ms: Option<f64>,
    pub median_ms: Option<f64>,
    pub p95_ms: Option<f64>,
    pub max_ms: Option<f64>,
    pub jitter_ms: Option<f64>,
}

/// Exact latency, TCP connection failure rate, and jitter calculation without synthetic values.
/// Note: for TCPing, `loss_pct` represents the TCP connection failure rate `(sent - received) / sent * 100`,
/// which is NOT identical to ICMP packet loss and must only be aggregated for measurable statuses (`ok`/`timeout`).
pub fn compute_rtt_stats(rtts: &[f64], sent: u32) -> RttStats {
    let received = rtts.len() as u32;
    let loss_pct = if sent == 0 {
        0.0
    } else {
        round2(((sent.saturating_sub(received)) as f64 / sent as f64) * 100.0).clamp(0.0, 100.0)
    };
    if rtts.is_empty() {
        return RttStats {
            received: 0,
            loss_pct,
            min_ms: None,
            avg_ms: None,
            median_ms: None,
            p95_ms: None,
            max_ms: None,
            jitter_ms: None,
        };
    }
    let sum: f64 = rtts.iter().sum();
    let avg_ms = round2(sum / rtts.len() as f64);
    let jitter_ms = if rtts.len() >= 2 {
        let diff_sum: f64 = rtts.windows(2).map(|w| (w[1] - w[0]).abs()).sum();
        Some(round2(diff_sum / (rtts.len() - 1) as f64))
    } else {
        Some(0.0)
    };
    let mut sorted = rtts.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let n = sorted.len();
    let min_ms = round2(sorted[0]);
    let max_ms = round2(sorted[n - 1]);
    let median_ms = if n % 2 == 1 {
        round2(sorted[n / 2])
    } else {
        round2((sorted[n / 2 - 1] + sorted[n / 2]) / 2.0)
    };
    let p95_idx = ((n as f64 * 0.95).ceil() as usize)
        .saturating_sub(1)
        .min(n - 1);
    let p95_ms = round2(sorted[p95_idx]);
    RttStats {
        received,
        loss_pct,
        min_ms: Some(min_ms),
        avg_ms: Some(avg_ms),
        median_ms: Some(median_ms),
        p95_ms: Some(p95_ms),
        max_ms: Some(max_ms),
        jitter_ms,
    }
}

fn classify_io_error(err: &std::io::Error) -> NetSampleStatus {
    use std::io::ErrorKind;
    match err.kind() {
        ErrorKind::TimedOut => NetSampleStatus::Timeout,
        ErrorKind::ConnectionRefused => NetSampleStatus::Refused,
        _ if err.raw_os_error() == Some(97) => NetSampleStatus::Unsupported,
        _ => NetSampleStatus::NetworkError,
    }
}

async fn probe_single_target(
    target: ResolvedTarget,
    packets: u32,
    mut cancel: watch::Receiver<bool>,
) -> NetQualitySample {
    let packets = packets.clamp(1, 30);
    let interval = if loopback_test_enabled() {
        Duration::from_millis(15)
    } else {
        PROBE_INTERVAL
    };
    let connect_timeout = if loopback_test_enabled() {
        Duration::from_millis(500)
    } else {
        CONNECT_TIMEOUT
    };

    let mut rtts = Vec::with_capacity(packets as usize);
    let mut sent = 0u32;
    let mut timeout_count = 0u32;
    let mut refused_count = 0u32;
    let mut unsupported_count = 0u32;
    let mut net_error_count = 0u32;
    let mut last_error: Option<String> = None;

    for i in 0..packets {
        if *cancel.borrow() {
            break;
        }
        sent += 1;
        let started = Instant::now();
        let res = tokio::select! {
            _ = cancel.changed() => break,
            r = tokio::time::timeout(connect_timeout, TcpStream::connect(target.addr)) => r,
        };
        match res {
            Ok(Ok(stream)) => {
                let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                rtts.push(elapsed_ms);
                drop(stream);
            }
            Ok(Err(err)) => {
                let cls = classify_io_error(&err);
                match cls {
                    NetSampleStatus::Unsupported => unsupported_count += 1,
                    NetSampleStatus::Refused => refused_count += 1,
                    NetSampleStatus::Timeout => timeout_count += 1,
                    _ => net_error_count += 1,
                }
                last_error = Some(err.kind().to_string());
                // Fail fast on unsupported address family or target port refusing connections.
                if ((cls == NetSampleStatus::Unsupported
                    || matches!(
                        err.kind(),
                        std::io::ErrorKind::NetworkUnreachable
                            | std::io::ErrorKind::HostUnreachable
                            | std::io::ErrorKind::AddrNotAvailable
                    ))
                    && sent >= 2
                    && rtts.is_empty())
                    || (cls == NetSampleStatus::Refused && refused_count >= 3 && rtts.is_empty())
                {
                    break;
                }
            }
            Err(_) => {
                timeout_count += 1;
                last_error = Some("connect_timeout".to_owned());
            }
        }
        if i + 1 < packets {
            tokio::select! {
                _ = cancel.changed() => break,
                _ = tokio::time::sleep(interval) => {}
            }
        }
    }

    let stats = compute_rtt_stats(&rtts, sent);
    let status = if sent == 0 {
        NetSampleStatus::NoSamples
    } else if !rtts.is_empty() {
        NetSampleStatus::Ok
    } else if unsupported_count > 0
        && unsupported_count >= refused_count
        && unsupported_count >= timeout_count
        && unsupported_count >= net_error_count
    {
        NetSampleStatus::Unsupported
    } else if refused_count > 0
        && refused_count >= timeout_count
        && refused_count >= net_error_count
    {
        NetSampleStatus::Refused
    } else if timeout_count > 0 && timeout_count >= net_error_count {
        NetSampleStatus::Timeout
    } else if net_error_count > 0 {
        NetSampleStatus::NetworkError
    } else {
        NetSampleStatus::NoSamples
    };

    // Unmeasurable outcomes (refused / unsupported / network_error / no_samples) must not look like 100% loss.
    let reported_loss_pct = if matches!(status, NetSampleStatus::Ok | NetSampleStatus::Timeout) {
        stats.loss_pct
    } else {
        0.0
    };

    NetQualitySample {
        target_id: target.id,
        carrier: target.carrier,
        region: target.region,
        ip_version: target.ip_version,
        method: "tcping".to_owned(),
        status,
        sent,
        received: stats.received,
        loss_pct: reported_loss_pct,
        min_ms: stats.min_ms,
        avg_ms: stats.avg_ms,
        median_ms: stats.median_ms,
        p95_ms: stats.p95_ms,
        max_ms: stats.max_ms,
        jitter_ms: stats.jitter_ms,
        timeout_count,
        refused_count,
        error_count: unsupported_count.saturating_add(net_error_count),
        error: if status == NetSampleStatus::Ok {
            None
        } else {
            last_error
        },
    }
}

/// Run one full round of TCPing measurements against enabled allowlist targets.
pub async fn run_net_quality_round(
    enabled_ids: &[String],
    packets: u32,
    cancel: watch::Receiver<bool>,
) -> NetQualityRound {
    let ts = crate::unix_now_secs();
    let targets = resolve_targets(enabled_ids);
    let sem = Arc::new(Semaphore::new(MAX_CONCURRENCY));
    let stagger_step_ms = if loopback_test_enabled() { 0u64 } else { 20 };
    let mut handles = Vec::with_capacity(targets.len());
    for (idx, target) in targets.into_iter().enumerate() {
        let sem = Arc::clone(&sem);
        let mut cancel = cancel.clone();
        let stagger = Duration::from_millis(stagger_step_ms.saturating_mul(idx as u64));
        handles.push(tokio::spawn(async move {
            if !stagger.is_zero() {
                tokio::select! {
                    _ = cancel.changed() => return None,
                    _ = tokio::time::sleep(stagger) => {}
                }
            }
            let Ok(_permit) = sem.acquire_owned().await else {
                return None;
            };
            Some(probe_single_target(target, packets, cancel).await)
        }));
    }
    let mut samples = Vec::new();
    for handle in handles {
        if let Ok(Some(sample)) = handle.await {
            samples.push(sample);
        }
    }
    // Stable ordering by carrier, region, ip_version
    samples.sort_by(|a, b| {
        a.carrier
            .cmp(&b.carrier)
            .then_with(|| a.region.cmp(&b.region))
            .then_with(|| a.ip_version.cmp(&b.ip_version))
    });
    NetQualityRound { ts, samples }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shanghai_config_resolves_to_versioned_samples() {
        let targets = configured_targets(&["ct-sh".into(), "cm-sh".into()]);
        assert_eq!(targets[0].id, "ct-sh-v2");
        assert_eq!(targets[0].addr.to_string(), "101.226.101.195:443");
        assert_eq!(targets[1].id, "cm-sh-v2");
        assert_eq!(targets[1].addr.to_string(), "117.185.117.109:80");
    }

    #[test]
    fn rtt_stats_exact_median_p95_jitter_and_loss() {
        let stats = compute_rtt_stats(&[10.0, 20.0, 30.0, 40.0, 100.0], 10);
        assert_eq!(stats.received, 5);
        assert_eq!(stats.loss_pct, 50.0);
        assert_eq!(stats.min_ms, Some(10.0));
        assert_eq!(stats.max_ms, Some(100.0));
        assert_eq!(stats.avg_ms, Some(40.0));
        assert_eq!(stats.median_ms, Some(30.0));
        assert_eq!(stats.p95_ms, Some(100.0));
        // |20-10|+|30-20|+|40-30|+|100-40| = 90 / 4 = 22.5
        assert_eq!(stats.jitter_ms, Some(22.5));

        let empty = compute_rtt_stats(&[], 20);
        assert_eq!(empty.received, 0);
        assert_eq!(empty.loss_pct, 100.0);
        assert_eq!(empty.median_ms, None);
    }

    #[test]
    fn rtt_stats_even_median() {
        let stats = compute_rtt_stats(&[40.0, 10.0, 30.0, 20.0], 4);
        assert_eq!(stats.median_ms, Some(25.0));
        assert_eq!(stats.loss_pct, 0.0);
    }

    #[test]
    fn classifies_refused_timeout_and_unsupported_distinctly() {
        assert_eq!(
            classify_io_error(&std::io::Error::from(std::io::ErrorKind::ConnectionRefused)),
            NetSampleStatus::Refused
        );
        assert_eq!(
            classify_io_error(&std::io::Error::from(std::io::ErrorKind::TimedOut)),
            NetSampleStatus::Timeout
        );
        assert_eq!(
            classify_io_error(&std::io::Error::from_raw_os_error(101)),
            NetSampleStatus::NetworkError
        );
        assert_eq!(
            classify_io_error(&std::io::Error::from_raw_os_error(113)),
            NetSampleStatus::NetworkError
        );
        assert_eq!(
            classify_io_error(&std::io::Error::from_raw_os_error(97)),
            NetSampleStatus::Unsupported
        );
    }

    #[tokio::test]
    async fn closed_loopback_port_reports_refused_without_100pct_loss() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        let target = ResolvedTarget {
            id: "test-closed".to_owned(),
            carrier: "telecom".to_owned(),
            region: "bj".to_owned(),
            ip_version: 4,
            addr,
        };
        let (_tx, rx) = watch::channel(false);
        let sample = probe_single_target(target, 5, rx).await;
        assert_eq!(sample.status, NetSampleStatus::Refused);
        assert_eq!(sample.received, 0);
        assert_eq!(sample.refused_count, sample.sent);
        assert_eq!(sample.loss_pct, 0.0);
        assert!(sample.sent <= 3, "should fail fast on refused port");
    }
}
