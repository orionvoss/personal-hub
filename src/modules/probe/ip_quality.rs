//! Server-side IP attribute, PTR reverse DNS, and multi-database risk quality lookup.
//!
//! - Always runs on the main server only; third-party API keys NEVER leave the main server.
//! - Keeps each database's raw score, scale, risk level, and flags separate (never averaged).
//! - Explicitly distinguishes ok / not_configured / quota_exceeded / failed / unsupported.
//! - Invalidates previous IP snapshots when a server's public IP changes.

use super::{secrets::ProbeSecrets, storage::ProbeDb};
use probe_core::{
    loopback_test_enabled, parse_loopback_http_url, read_bounded_body, unix_now_secs,
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio::{net::UdpSocket, sync::Semaphore, task::JoinSet};

const LOOKUP_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_IP_CONCURRENCY: usize = 6;

#[derive(Debug, Clone, Copy, Serialize)]
pub(crate) struct IpProviderDef {
    pub(crate) id: &'static str,
    pub(crate) label: &'static str,
    pub(crate) kind: &'static str, // meta | risk
    pub(crate) requires_key: bool,
    pub(crate) supports_optional_key: bool,
    pub(crate) score_scale: Option<&'static str>,
    pub(crate) free_tier_note: &'static str,
}

pub(crate) const IP_PROVIDERS: &[IpProviderDef] = &[
    IpProviderDef {
        id: "ipapi_is",
        label: "ipapi.is",
        kind: "risk",
        requires_key: false,
        supports_optional_key: true,
        score_scale: Some("flags_only"),
        free_tier_note: "免 Key ~30/日；免费 Key 1,000/日",
    },
    IpProviderDef {
        id: "ipwho_is",
        label: "ipwho.is",
        kind: "meta",
        requires_key: false,
        supports_optional_key: false,
        score_scale: None,
        free_tier_note: "免 Key ~2,000/日",
    },
    IpProviderDef {
        id: "ip2location",
        label: "IP2Location.io",
        kind: "meta",
        requires_key: false,
        supports_optional_key: true,
        score_scale: Some("flags_only"),
        free_tier_note: "免 Key 1,000/日；免费 Key 50,000/月",
    },
    IpProviderDef {
        id: "dbip",
        label: "DB-IP",
        kind: "meta",
        requires_key: false,
        supports_optional_key: false,
        score_scale: None,
        free_tier_note: "免 Key 基础地理定位",
    },
    IpProviderDef {
        id: "ipinfo",
        label: "IPinfo",
        kind: "meta",
        requires_key: false,
        supports_optional_key: true,
        score_scale: None,
        free_tier_note: "免 Key ~1,000/日；支持 Lite Token",
    },
    IpProviderDef {
        id: "abuseipdb",
        label: "AbuseIPDB",
        kind: "risk",
        requires_key: true,
        supports_optional_key: false,
        score_scale: Some("0-100 abuse_confidence"),
        free_tier_note: "免费 Key ~1,000/日",
    },
    IpProviderDef {
        id: "ipregistry",
        label: "ipregistry",
        kind: "risk",
        requires_key: true,
        supports_optional_key: false,
        score_scale: Some("flags_only"),
        free_tier_note: "免费 Key ~3,000/月",
    },
    IpProviderDef {
        id: "ipqualityscore",
        label: "IPQualityScore",
        kind: "risk",
        requires_key: true,
        supports_optional_key: false,
        score_scale: Some("0-100 fraud_score"),
        free_tier_note: "需免费 Key（有限额度）",
    },
    IpProviderDef {
        id: "scamalytics",
        label: "Scamalytics",
        kind: "risk",
        requires_key: true,
        supports_optional_key: false,
        score_scale: Some("0-100 fraud_score"),
        free_tier_note: "格式：用户名:密钥",
    },
];

pub(crate) fn is_valid_key_provider(provider: &str) -> bool {
    IP_PROVIDERS
        .iter()
        .any(|p| p.id == provider && (p.requires_key || p.supports_optional_key))
}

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

fn provider_url_with_base(
    provider: &str,
    ip: &str,
    api_key: Option<&str>,
    mock_base: Option<&str>,
) -> Option<String> {
    if let Some(base) = mock_base
        && let Ok(mut u) = parse_loopback_http_url(base)
    {
        u.set_path(&format!("/ip/{provider}/{ip}"));
        return Some(u.to_string());
    }
    match provider {
        "ipapi_is" => match api_key {
            Some(k) => Some(format!("https://api.ipapi.is/?q={ip}&key={k}")),
            None => Some(format!("https://api.ipapi.is/?q={ip}")),
        },
        "ipwho_is" => Some(format!("https://ipwho.is/{ip}")),
        "ip2location" => match api_key {
            Some(k) => Some(format!("https://api.ip2location.io/?ip={ip}&key={k}")),
            None => Some(format!("https://api.ip2location.io/?ip={ip}")),
        },
        "dbip" => Some(format!("https://api.db-ip.com/v2/free/{ip}")),
        "ipinfo" => match api_key {
            Some(k) => Some(format!("https://ipinfo.io/{ip}/json?token={k}")),
            None => Some(format!("https://ipinfo.io/{ip}/json")),
        },
        "abuseipdb" => Some(format!(
            "https://api.abuseipdb.com/api/v2/check?ipAddress={ip}&maxAgeInDays=90"
        )),
        "ipregistry" => Some(format!("https://api.ipregistry.co/{ip}?key={}", api_key?)),
        "ipqualityscore" => Some(format!(
            "https://ipqualityscore.com/api/json/ip/{}/{ip}?strictness=1&fast=true",
            api_key?
        )),
        "scamalytics" => {
            let (user, key) = api_key?.split_once(':')?;
            let user = user.trim();
            let key = key.trim();
            if user.is_empty() || key.is_empty() {
                return None;
            }
            Some(format!(
                "https://api11.scamalytics.com/{user}/?key={key}&ip={ip}"
            ))
        }
        _ => None,
    }
}

fn risk_label_from_100(score: i64) -> &'static str {
    if score >= 75 {
        "high"
    } else if score >= 35 {
        "medium"
    } else {
        "low"
    }
}

fn extract_provider_fields(def: &IpProviderDef, json: &Value) -> SourceResult {
    let mut payload = json!({});
    let mut score = None;
    let mut risk_level = None;

    match def.id {
        "ipapi_is" => {
            payload["country"] = json["location"]["country"].clone();
            payload["country_code"] = json["location"]["country_code"].clone();
            payload["region"] = json["location"]["state"].clone();
            payload["city"] = json["location"]["city"].clone();
            payload["asn"] = json["asn"]["asn"].clone();
            payload["as_name"] = json["asn"]["org"].clone();
            payload["route"] = json["asn"]["route"].clone();
            payload["org"] = json["company"]["name"].clone();
            payload["company_type"] = json["company"]["type"].clone();
            payload["is_datacenter"] = json["is_datacenter"].clone();
            payload["is_proxy"] = json["is_proxy"].clone();
            payload["is_vpn"] = json["is_vpn"].clone();
            payload["is_tor"] = json["is_tor"].clone();
            payload["is_abuser"] = json["is_abuser"].clone();
            payload["is_mobile"] = json["is_mobile"].clone();
            if let Some(t) = json["company"]["type"].as_str() {
                payload["is_residential"] = json!(t.eq_ignore_ascii_case("isp"));
            }
            if let Some(rs) = json["company"]["abuser_score"].as_str() {
                payload["abuser_score_raw"] = json!(rs);
            }
        }
        "ipwho_is" => {
            if json["success"].as_bool() == Some(false) {
                return SourceResult {
                    source: def.id.to_owned(),
                    kind: def.kind.to_owned(),
                    status: "failed".to_owned(),
                    score: None,
                    score_scale: None,
                    risk_level: None,
                    payload: json!({}),
                    error: json["message"].as_str().map(str::to_owned),
                };
            }
            payload["country"] = json["country"].clone();
            payload["country_code"] = json["country_code"].clone();
            payload["region"] = json["region"].clone();
            payload["city"] = json["city"].clone();
            payload["asn"] = json["connection"]["asn"].clone();
            payload["as_name"] = json["connection"]["org"].clone();
            payload["isp"] = json["connection"]["isp"].clone();
            payload["org"] = json["connection"]["org"].clone();
        }
        "ip2location" => {
            payload["country"] = json["country_name"].clone();
            payload["country_code"] = json["country_code"].clone();
            payload["region"] = json["region_name"].clone();
            payload["city"] = json["city_name"].clone();
            payload["asn"] = json["asn"].clone();
            payload["as_name"] = json["as"].clone();
            payload["is_proxy"] = json["is_proxy"].clone();
        }
        "dbip" => {
            payload["country"] = json["countryName"].clone();
            payload["country_code"] = json["countryCode"].clone();
            payload["region"] = json["stateProv"].clone();
            payload["city"] = json["city"].clone();
        }
        "ipinfo" => {
            payload["country_code"] = json["country"].clone();
            payload["region"] = json["region"].clone();
            payload["city"] = json["city"].clone();
            payload["org"] = json["org"].clone();
            payload["hostname"] = json["hostname"].clone();
            if let Some(org) = json["org"].as_str()
                && let Some((asn, name)) = org.split_once(' ')
            {
                payload["asn"] = json!(asn.trim_start_matches("AS"));
                payload["as_name"] = json!(name);
            }
            if json["asn"].is_string() {
                payload["asn"] = json["asn"].clone();
            }
            if json["as_name"].is_string() {
                payload["as_name"] = json["as_name"].clone();
            }
        }
        "abuseipdb" => {
            let d = &json["data"];
            score = d["abuseConfidenceScore"].as_i64();
            risk_level = score.map(|s| risk_label_from_100(s).to_owned());
            payload["is_abuser"] = score.map(|s| json!(s >= 25)).unwrap_or(Value::Null);
            payload["total_reports"] = d["totalReports"].clone();
            payload["usage_type"] = d["usageType"].clone();
            payload["isp"] = d["isp"].clone();
            payload["country_code"] = d["countryCode"].clone();
            payload["is_tor"] = d["isTor"].clone();
            if let Some(ut) = d["usageType"].as_str() {
                let l = ut.to_ascii_lowercase();
                payload["is_datacenter"] =
                    json!(l.contains("data center") || l.contains("hosting"));
                payload["is_residential"] =
                    json!(l.contains("fixed line isp") || l.contains("residential"));
            }
        }
        "ipregistry" => {
            let sec = &json["security"];
            let conn = &json["connection"];
            payload["country"] = json["location"]["country"]["name"].clone();
            payload["country_code"] = json["location"]["country"]["code"].clone();
            payload["region"] = json["location"]["region"]["name"].clone();
            payload["city"] = json["location"]["city"].clone();
            payload["asn"] = conn["asn"].clone();
            payload["as_name"] = conn["organization"].clone();
            payload["route"] = conn["route"].clone();
            payload["company_type"] = conn["type"].clone();
            payload["org"] = json["company"]["name"].clone();
            payload["is_datacenter"] = sec["is_cloud_provider"].clone();
            payload["is_proxy"] = sec["is_proxy"].clone();
            payload["is_vpn"] = sec["is_vpn"].clone();
            payload["is_tor"] = sec["is_tor"].clone();
            payload["is_abuser"] = sec["is_abuser"].clone();
            payload["is_attacker"] = sec["is_attacker"].clone();
            payload["is_residential"] = conn["type"]
                .as_str()
                .map(|t| json!(t.eq_ignore_ascii_case("isp")))
                .unwrap_or(Value::Null);
            score = sec["threat_score"].as_i64();
            risk_level = score.map(|s| risk_label_from_100(s).to_owned());
        }
        "ipqualityscore" => {
            if json["success"].as_bool() == Some(false) {
                return SourceResult {
                    source: def.id.to_owned(),
                    kind: def.kind.to_owned(),
                    status: if json["message"]
                        .as_str()
                        .is_some_and(|m| m.to_ascii_lowercase().contains("limit"))
                    {
                        "quota_exceeded"
                    } else {
                        "failed"
                    }
                    .to_owned(),
                    score: None,
                    score_scale: def.score_scale.map(str::to_owned),
                    risk_level: None,
                    payload: json!({}),
                    error: json["message"].as_str().map(str::to_owned),
                };
            }
            score = json["fraud_score"].as_i64();
            risk_level = score.map(|s| risk_label_from_100(s).to_owned());
            payload["is_proxy"] = json["proxy"].clone();
            payload["is_vpn"] = json["vpn"].clone();
            payload["is_tor"] = json["tor"].clone();
            payload["is_abuser"] = json["recent_abuse"].clone();
            payload["is_datacenter"] = json["hosted_provider"].clone();
            payload["company_type"] = json["connection_type"].clone();
            payload["is_residential"] = json["connection_type"]
                .as_str()
                .map(|t| json!(t.eq_ignore_ascii_case("residential")))
                .unwrap_or(Value::Null);
            payload["isp"] = json["ISP"].clone();
            payload["asn"] = json["asn"].clone();
            payload["org"] = json["organization"].clone();
        }
        "scamalytics" => {
            score = json["score"]
                .as_i64()
                .or_else(|| json["score"].as_str().and_then(|s| s.parse::<i64>().ok()));
            risk_level = json["risk"]
                .as_str()
                .map(str::to_owned)
                .or_else(|| score.map(|s| risk_label_from_100(s).to_owned()));
            payload["is_proxy"] = flag_yes_no(&json["proxy"]);
            payload["is_vpn"] = flag_yes_no(&json["vpn"]);
            payload["is_tor"] = flag_yes_no(&json["tor"]);
            payload["company_type"] = json["connection_type"].clone();
            payload["country"] = json["country"].clone();
            payload["region"] = json["region"].clone();
            payload["city"] = json["city"].clone();
            payload["asn"] = json["asn"].clone();
        }
        _ => {}
    }

    SourceResult {
        source: def.id.to_owned(),
        kind: def.kind.to_owned(),
        status: "ok".to_owned(),
        score,
        score_scale: def.score_scale.map(str::to_owned),
        risk_level,
        payload,
        error: None,
    }
}

fn flag_yes_no(v: &Value) -> Value {
    match v {
        Value::Bool(b) => Value::Bool(*b),
        Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "yes" | "true" | "1" => Value::Bool(true),
            "no" | "false" | "0" => Value::Bool(false),
            _ => Value::Null,
        },
        _ => Value::Null,
    }
}

async fn query_provider(
    client: &reqwest::Client,
    def: &IpProviderDef,
    ip: &str,
    api_key: Option<String>,
    mock_base: Option<&str>,
) -> SourceResult {
    if def.requires_key && api_key.is_none() && mock_base.is_none() {
        return SourceResult {
            source: def.id.to_owned(),
            kind: def.kind.to_owned(),
            status: "not_configured".to_owned(),
            score: None,
            score_scale: def.score_scale.map(str::to_owned),
            risk_level: None,
            payload: json!({}),
            error: Some("未配置 API Key".to_owned()),
        };
    }
    let Some(url) = provider_url_with_base(def.id, ip, api_key.as_deref(), mock_base) else {
        return SourceResult {
            source: def.id.to_owned(),
            kind: def.kind.to_owned(),
            status: "not_configured".to_owned(),
            score: None,
            score_scale: def.score_scale.map(str::to_owned),
            risk_level: None,
            payload: json!({}),
            error: Some("API Key 格式无效或未配置".to_owned()),
        };
    };

    let mut req = client.get(&url);
    if def.id == "abuseipdb"
        && let Some(ref k) = api_key
    {
        req = req.header("Key", k).header("Accept", "application/json");
    }
    let resp = match req.send().await {
        Ok(r) => r,
        Err(e) => {
            return SourceResult {
                source: def.id.to_owned(),
                kind: def.kind.to_owned(),
                status: "failed".to_owned(),
                score: None,
                score_scale: def.score_scale.map(str::to_owned),
                risk_level: None,
                payload: json!({}),
                error: Some(if e.is_timeout() {
                    "请求超时".to_owned()
                } else {
                    "连接失败".to_owned()
                }),
            };
        }
    };
    let status = resp.status();
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return SourceResult {
            source: def.id.to_owned(),
            kind: def.kind.to_owned(),
            status: "quota_exceeded".to_owned(),
            score: None,
            score_scale: def.score_scale.map(str::to_owned),
            risk_level: None,
            payload: json!({}),
            error: Some("配额已耗尽或触发限流 (HTTP 429)".to_owned()),
        };
    }
    if !status.is_success() {
        return SourceResult {
            source: def.id.to_owned(),
            kind: def.kind.to_owned(),
            status: "failed".to_owned(),
            score: None,
            score_scale: def.score_scale.map(str::to_owned),
            risk_level: None,
            payload: json!({}),
            error: Some(format!("HTTP {}", status.as_u16())),
        };
    }
    let Ok((bytes, truncated)) = read_bounded_body(resp, 64 * 1024).await else {
        return SourceResult {
            source: def.id.to_owned(),
            kind: def.kind.to_owned(),
            status: "failed".to_owned(),
            score: None,
            score_scale: def.score_scale.map(str::to_owned),
            risk_level: None,
            payload: json!({}),
            error: Some("响应读取失败".to_owned()),
        };
    };
    if truncated {
        return SourceResult {
            source: def.id.to_owned(),
            kind: def.kind.to_owned(),
            status: "failed".to_owned(),
            score: None,
            score_scale: def.score_scale.map(str::to_owned),
            risk_level: None,
            payload: json!({}),
            error: Some("响应体积超过 64 KiB 上限".to_owned()),
        };
    }
    let Ok(parsed) = serde_json::from_slice::<Value>(&bytes) else {
        return SourceResult {
            source: def.id.to_owned(),
            kind: def.kind.to_owned(),
            status: "failed".to_owned(),
            score: None,
            score_scale: def.score_scale.map(str::to_owned),
            risk_level: None,
            payload: json!({}),
            error: Some("返回非有效 JSON".to_owned()),
        };
    };
    extract_provider_fields(def, &parsed)
}

/// Pure RFC 1035 UDP PTR resolver (supports IPv4 & IPv6, zero external crates).
pub(crate) async fn lookup_ptr(ip: IpAddr) -> Option<String> {
    if loopback_test_enabled() {
        return None;
    }
    let qname = match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            format!("{}.{}.{}.{}.in-addr.arpa", o[3], o[2], o[1], o[0])
        }
        IpAddr::V6(v6) => {
            let mut parts = Vec::with_capacity(34);
            for b in v6.octets().iter().rev() {
                parts.push(format!("{:x}", b & 0x0f));
                parts.push(format!("{:x}", (b >> 4) & 0x0f));
            }
            parts.push("ip6".to_owned());
            parts.push("arpa".to_owned());
            parts.join(".")
        }
    };
    let resolver = read_system_nameserver()
        .unwrap_or(SocketAddr::new(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)), 53));
    let query = encode_ptr_query(&qname)?;
    let bind_addr: SocketAddr = if resolver.is_ipv6() {
        SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0)
    } else {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0)
    };
    let sock = UdpSocket::bind(bind_addr).await.ok()?;
    sock.connect(resolver).await.ok()?;
    sock.send(&query).await.ok()?;
    let mut buf = [0u8; 512];
    let n = tokio::time::timeout(Duration::from_secs(3), sock.recv(&mut buf))
        .await
        .ok()?
        .ok()?;
    decode_ptr_response(&buf[..n])
}

fn read_system_nameserver() -> Option<SocketAddr> {
    let content = fs::read_to_string("/etc/resolv.conf").ok()?;
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("nameserver")
            && let Ok(ip) = rest.trim().parse::<IpAddr>()
        {
            return Some(SocketAddr::new(ip, 53));
        }
    }
    None
}

fn encode_ptr_query(qname: &str) -> Option<Vec<u8>> {
    let mut pkt = Vec::with_capacity(64);
    let mut id = [0u8; 2];
    let _ = getrandom::fill(&mut id);
    pkt.extend_from_slice(&id);
    pkt.extend_from_slice(&[0x01, 0x00]); // RD=1
    pkt.extend_from_slice(&[0x00, 0x01]); // QDCOUNT=1
    pkt.extend_from_slice(&[0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    for label in qname.split('.') {
        if label.is_empty() || label.len() > 63 {
            return None;
        }
        pkt.push(label.len() as u8);
        pkt.extend_from_slice(label.as_bytes());
    }
    pkt.push(0);
    pkt.extend_from_slice(&[0x00, 0x0c]); // QTYPE=PTR
    pkt.extend_from_slice(&[0x00, 0x01]); // QCLASS=IN
    Some(pkt)
}

fn skip_dns_name(pkt: &[u8], mut off: usize) -> Option<usize> {
    while off < pkt.len() {
        let len = pkt[off];
        if len == 0 {
            return Some(off + 1);
        }
        if len & 0xc0 == 0xc0 {
            return if off + 1 < pkt.len() {
                Some(off + 2)
            } else {
                None
            };
        }
        off = off.checked_add(1 + len as usize)?;
    }
    None
}

fn read_dns_name(pkt: &[u8], mut off: usize) -> Option<String> {
    let mut labels = Vec::new();
    let mut jumps = 0u8;
    while off < pkt.len() && jumps < 16 {
        let len = pkt[off];
        if len == 0 {
            break;
        }
        if len & 0xc0 == 0xc0 {
            if off + 1 >= pkt.len() {
                return None;
            }
            let ptr = (((len & 0x3f) as usize) << 8) | (pkt[off + 1] as usize);
            off = ptr;
            jumps += 1;
            continue;
        }
        let start = off + 1;
        let end = start.checked_add(len as usize)?;
        if end > pkt.len() {
            return None;
        }
        labels.push(std::str::from_utf8(&pkt[start..end]).ok()?.to_owned());
        off = end;
    }
    if labels.is_empty() {
        None
    } else {
        Some(labels.join("."))
    }
}

fn decode_ptr_response(pkt: &[u8]) -> Option<String> {
    if pkt.len() < 12 {
        return None;
    }
    let rcode = pkt[3] & 0x0f;
    if rcode != 0 {
        return None;
    }
    let qdcount = u16::from_be_bytes([pkt[4], pkt[5]]) as usize;
    let ancount = u16::from_be_bytes([pkt[6], pkt[7]]) as usize;
    let mut off = 12;
    for _ in 0..qdcount {
        off = skip_dns_name(pkt, off)? + 4;
    }
    for _ in 0..ancount {
        off = skip_dns_name(pkt, off)?;
        if off + 10 > pkt.len() {
            return None;
        }
        let rtype = u16::from_be_bytes([pkt[off], pkt[off + 1]]);
        let rdlen = u16::from_be_bytes([pkt[off + 8], pkt[off + 9]]) as usize;
        off += 10;
        if off + rdlen > pkt.len() {
            return None;
        }
        if rtype == 12 {
            return read_dns_name(pkt, off);
        }
        off += rdlen;
    }
    None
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

    let mut decrypted = std::collections::HashMap::new();
    let mut key_errors = std::collections::HashMap::new();
    for (prov, enc) in stored_keys {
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
    let want_risk = matches!(scope, IpRefreshScope::All | IpRefreshScope::RiskOnly);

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
        let included = (def.kind == "meta" && want_meta) || (def.kind == "risk" && want_risk);
        if !included {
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
        // Verify the server still holds this IP before marking rows current.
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
                    serde_json::to_string(&r.payload).unwrap_or_else(|_| "{}".to_owned()),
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

        // 1. All populates both meta and risk rows.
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

        // Backdate meta timestamp so any accidental overwrite is immediately detectable.
        db.call("backdate meta ts", |conn| {
            conn.execute(
                "UPDATE ip_quality_snapshots SET checked_at=1000 WHERE server_id='s1' AND kind='meta'",
                [],
            )
        })
        .await
        .unwrap();
        assert!(meta_ts_before > 1000);

        // 2. RiskOnly queries ONLY risk providers and leaves meta current rows untouched.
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

        // 3. MetaOnly queries ONLY meta providers and leaves risk current rows untouched.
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
