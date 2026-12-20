//! Third-party IP metadata and risk provider definitions, key validation, URL building, and parsing.

use super::{IpRefreshScope, SourceResult};
use axum::http::HeaderValue;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use probe_core::{parse_loopback_http_url, read_bounded_body};
use reqwest::Url;
use serde::Serialize;
use serde_json::{Value, json};

// Encode every character outside RFC 3986 unreserved characters for single path segments.
const PATH_SEGMENT_SET: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');
// RFC 3986 pchar permits ':' in path segments, preserving IPv6 literals like 2001:db8::1.
const IP_PATH_SEGMENT_SET: &AsciiSet = &PATH_SEGMENT_SET.remove(b':');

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

pub(crate) fn provider_matches_scope(def: &IpProviderDef, scope: IpRefreshScope) -> bool {
    match scope {
        IpRefreshScope::All => true,
        IpRefreshScope::RiskOnly => def.kind == "risk",
        IpRefreshScope::MetaOnly => def.kind == "meta",
    }
}

pub(crate) fn validate_provider_api_key<'a>(
    provider: &str,
    raw: &'a str,
) -> Result<&'a str, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 {
        return Err("invalid_api_key");
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("invalid_api_key");
    }
    match provider {
        "abuseipdb" => {
            if !trimmed.is_ascii() || trimmed.bytes().any(|b| !(0x21..=0x7e).contains(&b)) {
                return Err("invalid_api_key");
            }
            HeaderValue::from_str(trimmed).map_err(|_| "invalid_api_key")?;
        }
        "scamalytics" => {
            let (user, key) = trimmed.split_once(':').ok_or("invalid_api_key")?;
            let user = user.trim();
            let key = key.trim();
            if user.is_empty()
                || key.is_empty()
                || user == "."
                || user == ".."
                || user.contains(['/', '\\'])
            {
                return Err("invalid_api_key");
            }
        }
        _ => {}
    }
    Ok(trimmed)
}

fn push_encoded_segment(url: &mut Url, segment: &str) {
    let encoded = utf8_percent_encode(segment, PATH_SEGMENT_SET).to_string();
    let mut path = url.path().trim_end_matches('/').to_owned();
    path.push('/');
    path.push_str(&encoded);
    url.set_path(&path);
}

fn push_ip_segment(url: &mut Url, ip: &str) {
    let encoded = utf8_percent_encode(ip, IP_PATH_SEGMENT_SET).to_string();
    let mut path = url.path().trim_end_matches('/').to_owned();
    path.push('/');
    path.push_str(&encoded);
    url.set_path(&path);
}

pub(super) fn provider_url_with_base(
    provider: &str,
    ip: &str,
    api_key: Option<&str>,
    mock_base: Option<&str>,
) -> Option<Url> {
    if let Some(base) = mock_base
        && let Ok(mut u) = parse_loopback_http_url(base)
    {
        u.set_path("/");
        push_encoded_segment(&mut u, "ip");
        push_encoded_segment(&mut u, provider);
        push_ip_segment(&mut u, ip);
        return Some(u);
    }
    match provider {
        "ipapi_is" => {
            let mut u = Url::parse("https://api.ipapi.is/").ok()?;
            let mut pairs = u.query_pairs_mut();
            pairs.append_pair("q", ip);
            if let Some(k) = api_key {
                pairs.append_pair("key", k);
            }
            drop(pairs);
            Some(u)
        }
        "ipwho_is" => {
            let mut u = Url::parse("https://ipwho.is/").ok()?;
            push_ip_segment(&mut u, ip);
            Some(u)
        }
        "ip2location" => {
            let mut u = Url::parse("https://api.ip2location.io/").ok()?;
            let mut pairs = u.query_pairs_mut();
            pairs.append_pair("ip", ip);
            if let Some(k) = api_key {
                pairs.append_pair("key", k);
            }
            drop(pairs);
            Some(u)
        }
        "dbip" => {
            let mut u = Url::parse("https://api.db-ip.com/v2/free").ok()?;
            push_ip_segment(&mut u, ip);
            Some(u)
        }
        "ipinfo" => {
            let mut u = Url::parse("https://ipinfo.io/").ok()?;
            push_ip_segment(&mut u, ip);
            push_encoded_segment(&mut u, "json");
            if let Some(k) = api_key {
                u.query_pairs_mut().append_pair("token", k);
            }
            Some(u)
        }
        "abuseipdb" => {
            let mut u = Url::parse("https://api.abuseipdb.com/api/v2/check").ok()?;
            u.query_pairs_mut()
                .append_pair("ipAddress", ip)
                .append_pair("maxAgeInDays", "90");
            Some(u)
        }
        "ipregistry" => {
            let key = api_key?;
            let mut u = Url::parse("https://api.ipregistry.co/").ok()?;
            push_ip_segment(&mut u, ip);
            u.query_pairs_mut().append_pair("key", key);
            Some(u)
        }
        "ipqualityscore" => {
            let key = api_key?;
            let mut u = Url::parse("https://ipqualityscore.com/api/json/ip").ok()?;
            push_encoded_segment(&mut u, key);
            push_ip_segment(&mut u, ip);
            u.query_pairs_mut()
                .append_pair("strictness", "1")
                .append_pair("fast", "true");
            Some(u)
        }
        "scamalytics" => {
            let (user, key) = api_key?.split_once(':')?;
            let user = user.trim();
            let key = key.trim();
            if user.is_empty()
                || key.is_empty()
                || user == "."
                || user == ".."
                || user.contains(['/', '\\'])
            {
                return None;
            }
            let mut u = Url::parse("https://api11.scamalytics.com/").ok()?;
            push_encoded_segment(&mut u, user);
            let mut path = u.path().to_owned();
            path.push('/');
            u.set_path(&path);
            u.query_pairs_mut()
                .append_pair("key", key)
                .append_pair("ip", ip);
            Some(u)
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

fn failed_result(def: &IpProviderDef, status: &str, error: String) -> SourceResult {
    SourceResult {
        source: def.id.to_owned(),
        kind: def.kind.to_owned(),
        status: status.to_owned(),
        score: None,
        score_scale: def.score_scale.map(str::to_owned),
        risk_level: None,
        payload: json!({}),
        error: Some(error),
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

pub(super) async fn query_provider(
    client: &reqwest::Client,
    def: &IpProviderDef,
    ip: &str,
    api_key: Option<String>,
    mock_base: Option<&str>,
) -> SourceResult {
    if def.requires_key && api_key.is_none() && mock_base.is_none() {
        return failed_result(def, "not_configured", "未配置 API Key".to_owned());
    }
    let Some(url) = provider_url_with_base(def.id, ip, api_key.as_deref(), mock_base) else {
        return failed_result(def, "not_configured", "API Key 格式无效或未配置".to_owned());
    };

    let mut req = client.get(url);
    if def.id == "abuseipdb"
        && let Some(ref k) = api_key
    {
        let Ok(header) = HeaderValue::from_str(k) else {
            return failed_result(def, "not_configured", "API Key 格式无效或未配置".to_owned());
        };
        req = req
            .header("Key", header)
            .header("Accept", "application/json");
    }
    let resp = match req.send().await {
        Ok(r) => r,
        Err(e) => {
            return failed_result(
                def,
                "failed",
                if e.is_timeout() {
                    "请求超时".to_owned()
                } else {
                    "连接失败".to_owned()
                },
            );
        }
    };
    let status = resp.status();
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return failed_result(
            def,
            "quota_exceeded",
            "配额已耗尽或触发限流 (HTTP 429)".to_owned(),
        );
    }
    if !status.is_success() {
        return failed_result(def, "failed", format!("HTTP {}", status.as_u16()));
    }
    let Ok((bytes, truncated)) = read_bounded_body(resp, 64 * 1024).await else {
        return failed_result(def, "failed", "响应读取失败".to_owned());
    };
    if truncated {
        return failed_result(def, "failed", "响应体积超过 64 KiB 上限".to_owned());
    }
    let Ok(parsed) = serde_json::from_slice::<Value>(&bytes) else {
        return failed_result(def, "failed", "返回非有效 JSON".to_owned());
    };
    extract_provider_fields(def, &parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_provider_keys_and_usernames_once_and_rejects_invalid_inputs() {
        let iq =
            provider_url_with_base("ipqualityscore", "2001:db8::1", Some("a/b+c%20d?e#f"), None)
                .unwrap();
        assert_eq!(
            iq.as_str(),
            "https://ipqualityscore.com/api/json/ip/a%2Fb%2Bc%2520d%3Fe%23f/2001:db8::1?strictness=1&fast=true"
        );

        let sc = provider_url_with_base(
            "scamalytics",
            "203.0.113.1",
            Some("my&user:p+w=d&x=1"),
            None,
        )
        .unwrap();
        assert_eq!(
            sc.as_str(),
            "https://api11.scamalytics.com/my%26user/?key=p%2Bw%3Dd%26x%3D1&ip=203.0.113.1"
        );

        let ir =
            provider_url_with_base("ipregistry", "203.0.113.1", Some("k&admin=1#x"), None).unwrap();
        assert_eq!(
            ir.as_str(),
            "https://api.ipregistry.co/203.0.113.1?key=k%26admin%3D1%23x"
        );

        let mock =
            provider_url_with_base("ipinfo", "2001:db8::1", None, Some("http://127.0.0.1:8080"))
                .unwrap();
        assert_eq!(mock.as_str(), "http://127.0.0.1:8080/ip/ipinfo/2001:db8::1");

        assert!(validate_provider_api_key("abuseipdb", "密钥").is_err());
        assert!(validate_provider_api_key("abuseipdb", "bad key").is_err());
        assert!(validate_provider_api_key("abuseipdb", "abc-123_XYZ").is_ok());
        assert!(validate_provider_api_key("scamalytics", "../evil:key").is_err());
        assert!(validate_provider_api_key("scamalytics", "user/sub:key").is_err());
        assert!(validate_provider_api_key("scamalytics", "user:").is_err());
        assert!(validate_provider_api_key("scamalytics", "user:secret").is_ok());
        assert!(
            provider_url_with_base("scamalytics", "203.0.113.1", Some("..:key"), None).is_none()
        );
    }
}
