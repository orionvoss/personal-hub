//! Controlled internet service availability & platform-reported region checks.
//!
//! Strictly avoids:
//! - Steam checks
//! - Treating bare HTTP 200 as available
//! - Substituting IP geolocation for platform-detected region
//! - Automated logins, paid playback, or CAPTCHA/restriction bypasses

use crate::{
    loopback_test_enabled, parse_loopback_http_url,
    protocol::{ServiceCheckResult, ServiceCheckStatus},
    read_bounded_body,
};
use std::{
    collections::BTreeSet,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    sync::Arc,
    time::Duration,
};
use tokio::sync::{Semaphore, watch};

const REQ_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_BODY_BYTES: usize = 256 * 1024;
const MAX_CONCURRENCY: usize = 2;
const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Debug, Clone, Copy)]
pub struct ServiceDef {
    pub id: &'static str,
    pub label: &'static str,
    pub category: &'static str,
    pub supports_ipv4: bool,
    pub supports_ipv6: bool,
    pub default_enabled: bool,
    pub note: &'static str,
}

/// 17 services across AI, Streaming, Music, Social, and Other (Steam excluded).
pub const SERVICES: &[ServiceDef] = &[
    ServiceDef {
        id: "chatgpt",
        label: "ChatGPT",
        category: "ai",
        supports_ipv4: true,
        supports_ipv6: true,
        default_enabled: true,
        note: "联合校验 OpenAI API 未授权地区响应与 Web 入口；仅 trace loc= 标为无法确认",
    },
    ServiceDef {
        id: "claude",
        label: "Claude",
        category: "ai",
        supports_ipv4: true,
        supports_ipv6: true,
        default_enabled: true,
        note: "检查 Anthropic 地区封锁与风控质询；无登录态入口可达记为部分可用",
    },
    ServiceDef {
        id: "gemini",
        label: "Gemini",
        category: "ai",
        supports_ipv4: true,
        supports_ipv6: true,
        default_enabled: true,
        note: "检查 Gemini 地区不支持提示与平台返回地区码（INNERTUBE_CONTEXT_GL）",
    },
    ServiceDef {
        id: "copilot",
        label: "Copilot",
        category: "ai",
        supports_ipv4: true,
        supports_ipv6: true,
        default_enabled: true,
        note: "检查 Copilot 地区不支持标记；无登录态入口可达记为部分可用",
    },
    ServiceDef {
        id: "grok",
        label: "Grok",
        category: "ai",
        supports_ipv4: true,
        supports_ipv6: true,
        default_enabled: true,
        note: "检查 Grok 地区限制与风控质询；无登录态入口可达记为部分可用",
    },
    ServiceDef {
        id: "netflix",
        label: "Netflix",
        category: "streaming",
        supports_ipv4: true,
        supports_ipv6: true,
        default_enabled: true,
        note: "跟进同域最多 1 次重定向，区分非自制剧完整支持、仅自制剧与地区不支持",
    },
    ServiceDef {
        id: "disney_plus",
        label: "Disney+",
        category: "streaming",
        supports_ipv4: true,
        supports_ipv6: true,
        default_enabled: true,
        note: "跟进同域最多 1 次重定向，检查错误码 73 与地区重定向路径",
    },
    ServiceDef {
        id: "youtube",
        label: "YouTube",
        category: "streaming",
        supports_ipv4: true,
        supports_ipv6: true,
        default_enabled: true,
        note: "读取 YouTube Premium 响应中的平台 countryCode",
    },
    ServiceDef {
        id: "prime_video",
        label: "Amazon Prime Video",
        category: "streaming",
        supports_ipv4: true,
        supports_ipv6: true,
        default_enabled: true,
        note: "读取 Prime Video 响应中的 currentTerritory",
    },
    ServiceDef {
        id: "spotify",
        label: "Spotify",
        category: "music",
        supports_ipv4: true,
        supports_ipv6: true,
        default_enabled: true,
        note: "检查 Spotify 地区限制及明确地区码（cc-lang / country 字段）",
    },
    ServiceDef {
        id: "youtube_music",
        label: "YouTube Music",
        category: "music",
        supports_ipv4: true,
        supports_ipv6: true,
        default_enabled: true,
        note: "读取 YouTube Music 响应中的国家码与地区限制",
    },
    ServiceDef {
        id: "tiktok",
        label: "TikTok",
        category: "social",
        supports_ipv4: true,
        supports_ipv6: false,
        default_enabled: true,
        note: "读取 TikTok 页面明确返回的 region 字段",
    },
    ServiceDef {
        id: "reddit",
        label: "Reddit",
        category: "social",
        supports_ipv4: true,
        supports_ipv6: true,
        default_enabled: true,
        note: "检查 Reddit 风控拦截；无登录态公开入口可达记为部分可用",
    },
    ServiceDef {
        id: "instagram",
        label: "Instagram",
        category: "social",
        supports_ipv4: true,
        supports_ipv6: true,
        default_enabled: true,
        note: "无登录态常仅能确认可达性或风控拦截，诚实标为无法确认",
    },
    ServiceDef {
        id: "x",
        label: "X",
        category: "social",
        supports_ipv4: true,
        supports_ipv6: true,
        default_enabled: true,
        note: "检查 X 质询与拦截；无登录态公开入口可达记为部分可用",
    },
    ServiceDef {
        id: "google",
        label: "Google",
        category: "other",
        supports_ipv4: true,
        supports_ipv6: true,
        default_enabled: true,
        note: "区分正常返回与异常流量/验证码（/sorry/）页面",
    },
    ServiceDef {
        id: "github",
        label: "GitHub",
        category: "other",
        supports_ipv4: true,
        supports_ipv6: false,
        default_enabled: true,
        note: "严格校验 GitHub API /meta 响应特征字段",
    },
];

pub fn default_enabled_service_ids() -> Vec<String> {
    SERVICES
        .iter()
        .filter(|s| s.default_enabled)
        .map(|s| s.id.to_owned())
        .collect()
}

pub fn find_service(id: &str) -> Option<&'static ServiceDef> {
    SERVICES.iter().find(|s| s.id == id)
}

#[derive(Debug)]
struct HttpSnapshot {
    status: u16,
    location: Option<String>,
    body: String,
    headers: Vec<(String, String)>,
}

fn build_client(ip_version: u8) -> Result<reqwest::Client, String> {
    let mut b = reqwest::Client::builder()
        .timeout(REQ_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(UA);
    if loopback_test_enabled() {
        b = b.no_proxy();
    } else {
        b = if ip_version == 6 {
            b.local_address(IpAddr::V6(Ipv6Addr::UNSPECIFIED))
        } else {
            b.local_address(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
        };
    }
    b.build().map_err(|e| format!("client init: {e}"))
}

fn service_url(service_id: &str, default_url: &str) -> String {
    if loopback_test_enabled()
        && let Ok(base) = std::env::var("PERSONAL_HUB_PROBE_SERVICE_MOCK_BASE")
        && let Ok(mut u) = parse_loopback_http_url(&base)
    {
        let path = match service_id {
            "netflix_orig" => "/netflix/orig",
            "netflix_non_orig" => "/netflix/non_orig",
            "chatgpt_api" => "/chatgpt/api",
            "chatgpt_trace" => "/chatgpt/trace",
            other => {
                u.set_path(&format!("/{other}"));
                return u.to_string();
            }
        };
        u.set_path(path);
        return u.to_string();
    }
    default_url.to_owned()
}

async fn fetch_snapshot(client: &reqwest::Client, url: &str) -> Result<HttpSnapshot, String> {
    let resp = client.get(url).send().await.map_err(|e| {
        if e.is_timeout() {
            "timeout".to_owned()
        } else {
            "connect_failed".to_owned()
        }
    })?;
    let status = resp.status().as_u16();
    let location = resp
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let headers = resp
        .headers()
        .iter()
        .filter_map(|(k, v)| Some((k.as_str().to_ascii_lowercase(), v.to_str().ok()?.to_owned())))
        .collect();
    let (bytes, _truncated) = read_bounded_body(resp, MAX_BODY_BYTES)
        .await
        .map_err(|_| "read_failed".to_owned())?;
    let body = String::from_utf8_lossy(&bytes).into_owned();
    Ok(HttpSnapshot {
        status,
        location,
        body,
        headers,
    })
}

fn is_valid_country_code(code: &str) -> bool {
    code.len() == 2 && code.bytes().all(|b| b.is_ascii_uppercase())
}

fn extract_quoted_field(body: &str, key: &str) -> Option<String> {
    let patterns = [format!("\"{key}\":\""), format!("\"{key}\": \"")];
    for pat in patterns {
        if let Some(pos) = body.find(&pat) {
            let rest = &body[pos + pat.len()..];
            if let Some(end) = rest.find('"') {
                let candidate = rest[..end].trim().to_ascii_uppercase();
                if is_valid_country_code(&candidate) {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

fn extract_trace_loc(body: &str) -> Option<String> {
    for line in body.lines() {
        if let Some(loc) = line.strip_prefix("loc=") {
            let c = loc.trim().to_ascii_uppercase();
            if is_valid_country_code(&c) {
                return Some(c);
            }
        }
    }
    None
}

fn extract_locale_region(location: &str, cc_first: bool) -> Option<String> {
    // Parse paths like /zh-hk/..., /en-us/..., /hk-en/..., or /sg/title/...
    let path = reqwest::Url::parse(location)
        .ok()
        .map(|u| u.path().to_owned())
        .unwrap_or_else(|| location.to_owned());
    for seg in path.split('/').filter(|s| !s.is_empty()).take(3) {
        if let Some((a, b)) = seg.split_once('-')
            && a.len() == 2
            && b.len() == 2
            && a.bytes().all(|c| c.is_ascii_alphabetic())
            && b.bytes().all(|c| c.is_ascii_alphabetic())
        {
            let code = (if cc_first { a } else { b }).to_ascii_uppercase();
            if is_valid_country_code(&code) {
                return Some(code);
            }
        }
    }
    None
}

fn resolve_same_host_redirect(base_url: &str, location: &str) -> Option<String> {
    let base = reqwest::Url::parse(base_url).ok()?;
    let target = base.join(location).ok()?;
    if target.host_str() == base.host_str()
        && target.scheme() == base.scheme()
        && target.port() == base.port()
    {
        Some(target.to_string())
    } else {
        None
    }
}

async fn fetch_same_host_once(client: &reqwest::Client, url: &str) -> Result<HttpSnapshot, String> {
    let first = fetch_snapshot(client, url).await?;
    if matches!(first.status, 301 | 302 | 303 | 307 | 308)
        && let Some(loc) = first.location.clone()
        && let Some(next_url) = resolve_same_host_redirect(url, &loc)
    {
        let mut second = fetch_snapshot(client, &next_url).await?;
        if second.location.is_none() {
            second.location = Some(loc);
        }
        return Ok(second);
    }
    Ok(first)
}

fn openai_api_region_blocked(body_lower: &str) -> bool {
    body_lower.contains("unsupported_country")
        || body_lower.contains("unsupported_country_region_territory")
        || body_lower.contains("country is not supported")
        || body_lower.contains("not available in your country")
}

fn openai_api_auth_ok(status: u16, body_lower: &str) -> bool {
    status == 401
        && (body_lower.contains("invalid_request_error")
            || body_lower.contains("didn't provide an api key")
            || body_lower.contains("missing bearer")
            || body_lower.contains("incorrect api key"))
}

fn has_cf_challenge(snap: &HttpSnapshot) -> bool {
    let lower = snap.body.to_ascii_lowercase();
    lower.contains("cf-challenge")
        || lower.contains("just a moment")
        || lower.contains("challenge-platform")
        || snap
            .headers
            .iter()
            .any(|(k, v)| k == "cf-mitigated" && v.eq_ignore_ascii_case("challenge"))
}

/// Pure response evaluator for unit testing without network access.
pub fn evaluate_single_snapshot(
    service_id: &str,
    status: u16,
    location: Option<&str>,
    body: &str,
) -> (ServiceCheckStatus, Option<String>, Option<String>) {
    let snap = HttpSnapshot {
        status,
        location: location.map(str::to_owned),
        body: body.to_owned(),
        headers: Vec::new(),
    };
    let lower = snap.body.to_ascii_lowercase();
    match service_id {
        "chatgpt" => {
            if openai_api_region_blocked(&lower) {
                return (
                    ServiceCheckStatus::RegionBlocked,
                    extract_quoted_field(body, "country"),
                    Some("平台明确返回地区不支持".to_owned()),
                );
            }
            if snap.status == 403 || has_cf_challenge(&snap) {
                return (
                    ServiceCheckStatus::Uncertain,
                    None,
                    Some(format!("HTTP {} / 触发风控质询", snap.status)),
                );
            }
            // Bare /cdn-cgi/trace only proves Cloudflare edge reachability, never full service access.
            if lower.contains("loc=") && !lower.contains("chatgpt") && !lower.contains("openai") {
                let edge = extract_trace_loc(body)
                    .map(|c| format!("（边缘定位 {c}）"))
                    .unwrap_or_default();
                return (
                    ServiceCheckStatus::Uncertain,
                    None,
                    Some(format!(
                        "仅 Cloudflare 边缘 trace 可达{edge}，不能证明 ChatGPT 服务可用"
                    )),
                );
            }
            if snap.status == 200 && (lower.contains("chatgpt") || lower.contains("openai")) {
                return (
                    ServiceCheckStatus::Partial,
                    None,
                    Some("仅 Web 公开入口可达，API 与登录态未证实".to_owned()),
                );
            }
            (
                ServiceCheckStatus::Uncertain,
                None,
                Some(format!("响应特征不足 (HTTP {})", snap.status)),
            )
        }
        "claude" => {
            if lower.contains("app-unavailable-in-region")
                || snap
                    .location
                    .as_deref()
                    .is_some_and(|l| l.contains("app-unavailable-in-region"))
            {
                return (
                    ServiceCheckStatus::RegionBlocked,
                    None,
                    Some("重定向或页面明确提示地区不可用".to_owned()),
                );
            }
            if has_cf_challenge(&snap) || snap.status == 403 {
                return (
                    ServiceCheckStatus::Uncertain,
                    None,
                    Some(format!("触发风控或 HTTP {}", snap.status)),
                );
            }
            if snap.status == 200 && (lower.contains("claude") || lower.contains("anthropic")) {
                return (
                    ServiceCheckStatus::Partial,
                    None,
                    Some("公开入口可达且未见地区封锁（未验证登录态使用）".to_owned()),
                );
            }
            (
                ServiceCheckStatus::Uncertain,
                None,
                Some(format!("无法从公开响应确认 (HTTP {})", snap.status)),
            )
        }
        "gemini" => {
            if lower.contains("gemini isn't currently supported in your country")
                || lower.contains("not available in your country")
                || snap
                    .location
                    .as_deref()
                    .is_some_and(|l| l.contains("faq") || l.contains("unsupported"))
            {
                return (
                    ServiceCheckStatus::RegionBlocked,
                    None,
                    Some("页面提示当前地区暂不支持".to_owned()),
                );
            }
            let region = {
                let marker = "INNERTUBE_CONTEXT_GL\":\"";
                body.find(marker)
                    .and_then(|pos| {
                        let c = body[pos + marker.len()..].get(..2)?.to_ascii_uppercase();
                        is_valid_country_code(&c).then_some(c)
                    })
                    .or_else(|| {
                        let marker = ",2,1,200,\"";
                        body.find(marker).and_then(|pos| {
                            let c = body[pos + marker.len()..].get(..2)?.to_ascii_uppercase();
                            is_valid_country_code(&c).then_some(c)
                        })
                    })
            };
            if snap.status == 200 && lower.contains("gemini") {
                if region.is_some() {
                    return (
                        ServiceCheckStatus::Available,
                        region,
                        Some("已读取平台地区码且未见地区封锁".to_owned()),
                    );
                }
                return (
                    ServiceCheckStatus::Partial,
                    None,
                    Some("公开入口可达，未提取到平台地区码".to_owned()),
                );
            }
            (
                ServiceCheckStatus::Uncertain,
                region,
                Some(format!("无法确认可用性 (HTTP {})", snap.status)),
            )
        }
        "copilot" => {
            if lower.contains("not available in your region")
                || lower.contains("region_not_supported")
            {
                return (
                    ServiceCheckStatus::RegionBlocked,
                    None,
                    Some("返回地区不支持标记".to_owned()),
                );
            }
            if snap.status == 200 && lower.contains("copilot") {
                return (
                    ServiceCheckStatus::Partial,
                    None,
                    Some("公开入口可达且未见地区封锁（未验证登录态使用）".to_owned()),
                );
            }
            (
                ServiceCheckStatus::Uncertain,
                None,
                Some(format!("无法确认 (HTTP {})", snap.status)),
            )
        }
        "grok" => {
            if lower.contains("not available in your region")
                || lower.contains("unavailable in your country")
            {
                return (
                    ServiceCheckStatus::RegionBlocked,
                    None,
                    Some("返回地区不可用提示".to_owned()),
                );
            }
            if has_cf_challenge(&snap) || snap.status == 403 {
                return (
                    ServiceCheckStatus::Uncertain,
                    None,
                    Some(format!("触发质询或 HTTP {}", snap.status)),
                );
            }
            if snap.status == 200 && lower.contains("grok") {
                return (
                    ServiceCheckStatus::Partial,
                    None,
                    Some("公开入口可达且未见地区封锁（未验证登录态使用）".to_owned()),
                );
            }
            (
                ServiceCheckStatus::Uncertain,
                None,
                Some(format!("无法确认 (HTTP {})", snap.status)),
            )
        }
        "disney_plus" => {
            if snap
                .location
                .as_deref()
                .is_some_and(|l| l.contains("unavailable") || l.contains("unsupported"))
                || lower.contains("unavailable in your region")
                || lower.contains("not available in your region")
                || lower.contains("error-code-73")
            {
                return (
                    ServiceCheckStatus::RegionBlocked,
                    None,
                    Some("地区不支持".to_owned()),
                );
            }
            let region = snap
                .location
                .as_deref()
                .and_then(|loc| extract_locale_region(loc, false));
            if snap.status == 200 && lower.contains("disney") {
                if region.is_some() {
                    return (
                        ServiceCheckStatus::Available,
                        region,
                        Some("已识别地区重定向且页面未见地区封锁".to_owned()),
                    );
                }
                return (
                    ServiceCheckStatus::Partial,
                    None,
                    Some("公开页面可达，未识别到明确地区路径".to_owned()),
                );
            }
            (
                ServiceCheckStatus::Uncertain,
                region,
                Some(format!("无明确解锁标记 (HTTP {})", snap.status)),
            )
        }
        "youtube" | "youtube_music" => {
            if lower.contains("is not available in your country")
                || lower.contains("not available in your region")
                || lower.contains("premium is not available")
            {
                let region = extract_quoted_field(body, "countryCode")
                    .or_else(|| extract_quoted_field(body, "INNERTUBE_CONTEXT_GL"));
                return (
                    ServiceCheckStatus::RegionBlocked,
                    region,
                    Some("平台明确返回地区不支持".to_owned()),
                );
            }
            let region = extract_quoted_field(body, "countryCode")
                .or_else(|| extract_quoted_field(body, "INNERTUBE_CONTEXT_GL"));
            if snap.status == 200 && region.is_some() {
                return (
                    ServiceCheckStatus::Available,
                    region,
                    Some("已读取平台返回 countryCode".to_owned()),
                );
            }
            (
                ServiceCheckStatus::Uncertain,
                region,
                Some(format!("未取得明确平台地区码 (HTTP {})", snap.status)),
            )
        }
        "prime_video" => {
            let region = extract_quoted_field(body, "currentTerritory");
            if lower.contains("service is not available in your location")
                || lower.contains("isn't available in your location")
            {
                return (
                    ServiceCheckStatus::RegionBlocked,
                    region,
                    Some("平台返回地区不可用".to_owned()),
                );
            }
            if snap.status == 200 && region.is_some() {
                return (
                    ServiceCheckStatus::Available,
                    region,
                    Some("已读取平台返回 currentTerritory".to_owned()),
                );
            }
            (
                ServiceCheckStatus::Uncertain,
                region,
                Some(format!("未读取到 currentTerritory (HTTP {})", snap.status)),
            )
        }
        "spotify" => {
            if lower.contains("not available in your country")
                || snap
                    .location
                    .as_deref()
                    .is_some_and(|l| l.contains("unavailable"))
            {
                return (
                    ServiceCheckStatus::RegionBlocked,
                    None,
                    Some("地区不支持".to_owned()),
                );
            }
            let region = extract_quoted_field(body, "country").or_else(|| {
                snap.location
                    .as_deref()
                    .and_then(|l| extract_locale_region(l, true))
            });
            if snap.status == 200 && lower.contains("spotify") {
                if region.is_some() {
                    return (
                        ServiceCheckStatus::Available,
                        region,
                        Some("已读取 Spotify 明确地区码".to_owned()),
                    );
                }
                return (
                    ServiceCheckStatus::Partial,
                    None,
                    Some("公开入口可达，未取得明确地区码".to_owned()),
                );
            }
            (
                ServiceCheckStatus::Uncertain,
                region,
                Some(format!("无法确认 (HTTP {})", snap.status)),
            )
        }
        "tiktok" => {
            let region = extract_quoted_field(body, "region");
            if lower.contains("not available in your country")
                || lower.contains("tiktok isn't available")
            {
                return (
                    ServiceCheckStatus::RegionBlocked,
                    region,
                    Some("平台提示地区不可用".to_owned()),
                );
            }
            if snap.status == 200 && region.is_some() {
                return (
                    ServiceCheckStatus::Available,
                    region,
                    Some("已读取平台返回 region".to_owned()),
                );
            }
            (
                ServiceCheckStatus::Uncertain,
                region,
                Some(format!("未取得明确平台 region (HTTP {})", snap.status)),
            )
        }
        "reddit" => {
            if snap.status == 403
                || lower.contains("whoa there, pardner")
                || lower.contains("blocked by network security")
            {
                return (
                    ServiceCheckStatus::Uncertain,
                    None,
                    Some("被网络风控拦截或需登录/质询".to_owned()),
                );
            }
            if snap.status == 200 && lower.contains("reddit") {
                return (
                    ServiceCheckStatus::Partial,
                    None,
                    Some("公开入口可达且未见风控拦截（未验证登录态使用）".to_owned()),
                );
            }
            (
                ServiceCheckStatus::Uncertain,
                None,
                Some(format!("无法确认 (HTTP {})", snap.status)),
            )
        }
        "instagram" => {
            if snap.status == 403 || snap.status == 429 || lower.contains("challenge") {
                return (
                    ServiceCheckStatus::Uncertain,
                    None,
                    Some(format!("风控拦截或限流 (HTTP {})", snap.status)),
                );
            }
            // Instagram requires login for full content; bare 200 cannot prove full availability.
            if (200..400).contains(&snap.status) {
                return (
                    ServiceCheckStatus::Uncertain,
                    None,
                    Some("无登录态仅确认可达，无法判定完整地区/可用性".to_owned()),
                );
            }
            (
                ServiceCheckStatus::Uncertain,
                None,
                Some(format!("HTTP {}", snap.status)),
            )
        }
        "x" => {
            if has_cf_challenge(&snap) || snap.status == 403 {
                return (
                    ServiceCheckStatus::Uncertain,
                    None,
                    Some(format!("触发质询或 HTTP {}", snap.status)),
                );
            }
            if snap.status == 200 && (lower.contains("twitter") || lower.contains("x.com")) {
                return (
                    ServiceCheckStatus::Partial,
                    None,
                    Some("公开入口可达（未验证登录态使用）".to_owned()),
                );
            }
            (
                ServiceCheckStatus::Uncertain,
                None,
                Some(format!("无法确认 (HTTP {})", snap.status)),
            )
        }
        "google" => {
            if lower.contains("unusual traffic")
                || snap.status == 429
                || snap
                    .location
                    .as_deref()
                    .is_some_and(|l| l.contains("/sorry/"))
            {
                return (
                    ServiceCheckStatus::Partial,
                    None,
                    Some("触发异常流量验证提示".to_owned()),
                );
            }
            if snap.status == 200 && lower.contains("google") {
                return (
                    ServiceCheckStatus::Available,
                    None,
                    Some("未触发异常流量验证".to_owned()),
                );
            }
            (
                ServiceCheckStatus::Uncertain,
                None,
                Some(format!("无法确认 (HTTP {})", snap.status)),
            )
        }
        "github" => {
            if snap.status == 200 && lower.contains("\"verifiable_password_authentication\"") {
                return (
                    ServiceCheckStatus::Available,
                    None,
                    Some("GitHub API /meta 特征校验通过".to_owned()),
                );
            }
            (
                ServiceCheckStatus::Uncertain,
                None,
                Some(format!("未取得 /meta 有效响应 (HTTP {})", snap.status)),
            )
        }
        _ => (
            ServiceCheckStatus::Uncertain,
            None,
            Some("无可靠公开判定规则".to_owned()),
        ),
    }
}

async fn check_chatgpt(
    client: &reqwest::Client,
    checked_at: i64,
    ip_version: u8,
) -> ServiceCheckResult {
    let web_url = service_url("chatgpt", "https://chatgpt.com/");
    let api_url = service_url("chatgpt_api", "https://api.openai.com/v1/models");
    let trace_url = service_url("chatgpt_trace", "https://chatgpt.com/cdn-cgi/trace");

    let web = fetch_snapshot(client, &web_url).await;
    let api = fetch_snapshot(client, &api_url).await;
    let edge_loc = fetch_snapshot(client, &trace_url)
        .await
        .ok()
        .filter(|s| s.status == 200)
        .and_then(|s| extract_trace_loc(&s.body));
    let edge_note = edge_loc
        .as_deref()
        .map(|c| format!("（边缘 trace: {c}，仅作路由参考）"))
        .unwrap_or_default();

    let web_blocked = web
        .as_ref()
        .is_ok_and(|s| openai_api_region_blocked(&s.body.to_ascii_lowercase()));
    let api_blocked = api
        .as_ref()
        .is_ok_and(|s| openai_api_region_blocked(&s.body.to_ascii_lowercase()));
    if web_blocked || api_blocked {
        let region = api
            .as_ref()
            .ok()
            .and_then(|s| extract_quoted_field(&s.body, "country"))
            .or_else(|| {
                web.as_ref()
                    .ok()
                    .and_then(|s| extract_quoted_field(&s.body, "country"))
            });
        let http_status = api
            .as_ref()
            .ok()
            .map(|s| s.status)
            .or_else(|| web.as_ref().ok().map(|s| s.status));
        return ServiceCheckResult {
            service_id: "chatgpt".to_owned(),
            category: "ai".to_owned(),
            ip_version,
            status: ServiceCheckStatus::RegionBlocked,
            region,
            http_status,
            detail: Some(format!("平台明确返回地区不支持{edge_note}")),
            checked_at,
        };
    }

    let api_ok = api
        .as_ref()
        .is_ok_and(|s| openai_api_auth_ok(s.status, &s.body.to_ascii_lowercase()));
    let web_ok = web.as_ref().is_ok_and(|s| {
        let lower = s.body.to_ascii_lowercase();
        s.status == 200
            && !has_cf_challenge(s)
            && (lower.contains("chatgpt") || lower.contains("openai"))
    });
    let web_http = web.as_ref().ok().map(|s| s.status);
    let api_http = api.as_ref().ok().map(|s| s.status);

    if api_ok && web_ok {
        return ServiceCheckResult {
            service_id: "chatgpt".to_owned(),
            category: "ai".to_owned(),
            ip_version,
            status: ServiceCheckStatus::Available,
            region: None,
            http_status: web_http,
            detail: Some(format!(
                "OpenAI API 与 Web 入口均通过地区校验（未验证登录态对话）{edge_note}"
            )),
            checked_at,
        };
    }
    if api_ok {
        return ServiceCheckResult {
            service_id: "chatgpt".to_owned(),
            category: "ai".to_owned(),
            ip_version,
            status: ServiceCheckStatus::Partial,
            region: None,
            http_status: api_http,
            detail: Some(format!(
                "OpenAI API 通过地区校验，但 Web 入口触发风控或不可达{edge_note}"
            )),
            checked_at,
        };
    }
    if web_ok {
        return ServiceCheckResult {
            service_id: "chatgpt".to_owned(),
            category: "ai".to_owned(),
            ip_version,
            status: ServiceCheckStatus::Partial,
            region: None,
            http_status: web_http,
            detail: Some(format!(
                "仅 ChatGPT Web 公开入口可达，API 未证实{edge_note}"
            )),
            checked_at,
        };
    }
    if web.is_err() && api.is_err() && edge_loc.is_none() {
        return ServiceCheckResult {
            service_id: "chatgpt".to_owned(),
            category: "ai".to_owned(),
            ip_version,
            status: ServiceCheckStatus::ConnectFailed,
            region: None,
            http_status: None,
            detail: web.err().or_else(|| api.err()),
            checked_at,
        };
    }
    let detail = if let Some(loc) = edge_loc {
        format!("仅 Cloudflare 边缘 trace 可达（边缘定位 {loc}），不能证明 ChatGPT 服务可用")
    } else {
        format!("无法确认可用性（Web: {:?}, API: {:?}）", web_http, api_http)
    };
    ServiceCheckResult {
        service_id: "chatgpt".to_owned(),
        category: "ai".to_owned(),
        ip_version,
        status: ServiceCheckStatus::Uncertain,
        region: None,
        http_status: web_http.or(api_http),
        detail: Some(detail),
        checked_at,
    }
}

async fn check_netflix(
    client: &reqwest::Client,
    checked_at: i64,
    ip_version: u8,
) -> ServiceCheckResult {
    let non_orig_url = service_url("netflix_non_orig", "https://www.netflix.com/title/81280792");
    let orig_url = service_url("netflix_orig", "https://www.netflix.com/title/70143836");

    let non_orig = match fetch_same_host_once(client, &non_orig_url).await {
        Ok(s) => s,
        Err(err) => {
            return ServiceCheckResult {
                service_id: "netflix".to_owned(),
                category: "streaming".to_owned(),
                ip_version,
                status: ServiceCheckStatus::ConnectFailed,
                region: None,
                http_status: None,
                detail: Some(err),
                checked_at,
            };
        }
    };
    let region = non_orig
        .location
        .as_deref()
        .and_then(|loc| extract_locale_region(loc, false));
    if non_orig.status == 200
        && !non_orig.body.to_ascii_lowercase().contains("notavailable")
        && non_orig.body.to_ascii_lowercase().contains("netflix")
    {
        return ServiceCheckResult {
            service_id: "netflix".to_owned(),
            category: "streaming".to_owned(),
            ip_version,
            status: ServiceCheckStatus::Available,
            region,
            http_status: Some(non_orig.status),
            detail: Some("非自制剧页面可访问（完整支持）".to_owned()),
            checked_at,
        };
    }

    let orig = fetch_same_host_once(client, &orig_url).await;
    if let Ok(o) = orig {
        let orig_region = o
            .location
            .as_deref()
            .and_then(|loc| extract_locale_region(loc, false));
        if o.status == 200 && o.body.to_ascii_lowercase().contains("netflix") {
            return ServiceCheckResult {
                service_id: "netflix".to_owned(),
                category: "streaming".to_owned(),
                ip_version,
                status: ServiceCheckStatus::Partial,
                region: orig_region.or(region),
                http_status: Some(non_orig.status),
                detail: Some("仅自制剧可访问".to_owned()),
                checked_at,
            };
        }
    }

    let status = if matches!(non_orig.status, 403 | 404)
        || non_orig
            .location
            .as_deref()
            .is_some_and(|l| l.contains("notavailable"))
    {
        ServiceCheckStatus::RegionBlocked
    } else {
        ServiceCheckStatus::Uncertain
    };
    ServiceCheckResult {
        service_id: "netflix".to_owned(),
        category: "streaming".to_owned(),
        ip_version,
        status,
        region,
        http_status: Some(non_orig.status),
        detail: Some(if status == ServiceCheckStatus::RegionBlocked {
            "地区不支持或被拦截".to_owned()
        } else {
            format!("无法确认解锁状态 (HTTP {})", non_orig.status)
        }),
        checked_at,
    }
}

async fn check_single(
    def: &'static ServiceDef,
    client: &reqwest::Client,
    ip_version: u8,
) -> ServiceCheckResult {
    let checked_at = crate::unix_now_secs();
    if def.id == "netflix" {
        return check_netflix(client, checked_at, ip_version).await;
    }
    if def.id == "chatgpt" {
        return check_chatgpt(client, checked_at, ip_version).await;
    }
    let default_url = match def.id {
        "claude" => "https://claude.ai/login",
        "gemini" => "https://gemini.google.com/",
        "copilot" => "https://copilot.microsoft.com/",
        "grok" => "https://grok.com/",
        "disney_plus" => "https://www.disneyplus.com/",
        "youtube" => "https://www.youtube.com/premium",
        "prime_video" => "https://www.primevideo.com/",
        "spotify" => "https://open.spotify.com/",
        "youtube_music" => "https://music.youtube.com/",
        "tiktok" => "https://www.tiktok.com/",
        "reddit" => "https://www.reddit.com/",
        "instagram" => "https://www.instagram.com/",
        "x" => "https://x.com/",
        "google" => "https://www.google.com/",
        "github" => "https://api.github.com/meta",
        _ => {
            return ServiceCheckResult {
                service_id: def.id.to_owned(),
                category: def.category.to_owned(),
                ip_version,
                status: ServiceCheckStatus::Uncertain,
                region: None,
                http_status: None,
                detail: Some("未实现公开检测规则".to_owned()),
                checked_at,
            };
        }
    };

    let url = service_url(def.id, default_url);
    let snap = if def.id == "disney_plus" {
        fetch_same_host_once(client, &url).await
    } else {
        fetch_snapshot(client, &url).await
    };
    let snap = match snap {
        Ok(s) => s,
        Err(err) => {
            return ServiceCheckResult {
                service_id: def.id.to_owned(),
                category: def.category.to_owned(),
                ip_version,
                status: ServiceCheckStatus::ConnectFailed,
                region: None,
                http_status: None,
                detail: Some(err),
                checked_at,
            };
        }
    };

    let (status, region, detail) =
        evaluate_single_snapshot(def.id, snap.status, snap.location.as_deref(), &snap.body);
    ServiceCheckResult {
        service_id: def.id.to_owned(),
        category: def.category.to_owned(),
        ip_version,
        status,
        region,
        http_status: Some(snap.status),
        detail,
        checked_at,
    }
}

/// Run checks for enabled services (or a single specified service).
pub async fn run_service_checks(
    enabled_ids: &[String],
    only_service: Option<&str>,
    only_ip_version: Option<u8>,
    cancel: watch::Receiver<bool>,
) -> Vec<ServiceCheckResult> {
    let allowed: BTreeSet<&str> = enabled_ids.iter().map(String::as_str).collect();
    let targets: Vec<(&'static ServiceDef, u8)> = SERVICES
        .iter()
        .filter(|def| match only_service {
            Some(id) => def.id == id,
            None => allowed.contains(def.id),
        })
        .flat_map(|def| {
            let mut families = Vec::new();
            if def.supports_ipv4 && only_ip_version.is_none_or(|v| v == 4) {
                families.push((def, 4u8));
            }
            if def.supports_ipv6 && only_ip_version.is_none_or(|v| v == 6) {
                families.push((def, 6u8));
            }
            families
        })
        .collect();

    let client_v4 = build_client(4).ok().map(Arc::new);
    let client_v6 = build_client(6).ok().map(Arc::new);
    let sem = Arc::new(Semaphore::new(MAX_CONCURRENCY));
    let mut handles = Vec::new();

    for (def, ip_version) in targets {
        let sem = Arc::clone(&sem);
        let cancel = cancel.clone();
        let client = if ip_version == 6 {
            client_v6.clone()
        } else {
            client_v4.clone()
        };
        handles.push(tokio::spawn(async move {
            let Ok(_permit) = sem.acquire_owned().await else {
                return None;
            };
            if *cancel.borrow() {
                return None;
            }
            let Some(client) = client else {
                return Some(ServiceCheckResult {
                    service_id: def.id.to_owned(),
                    category: def.category.to_owned(),
                    ip_version,
                    status: ServiceCheckStatus::ConnectFailed,
                    region: None,
                    http_status: None,
                    detail: Some("HTTP 客户端初始化失败".to_owned()),
                    checked_at: crate::unix_now_secs(),
                });
            };
            Some(check_single(def, &client, ip_version).await)
        }));
    }

    let mut results = Vec::new();
    for handle in handles {
        if let Ok(Some(res)) = handle.await {
            results.push(res);
        }
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_treats_bare_http_200_as_available() {
        let (st, reg, _) = evaluate_single_snapshot("youtube", 200, None, "<html>ok</html>");
        assert_eq!(st, ServiceCheckStatus::Uncertain);
        assert_eq!(reg, None);

        let (st_ig, _, _) =
            evaluate_single_snapshot("instagram", 200, None, "<html>instagram</html>");
        assert_eq!(st_ig, ServiceCheckStatus::Uncertain);

        let (st_prime, _, _) =
            evaluate_single_snapshot("prime_video", 200, None, "<html>prime</html>");
        assert_eq!(st_prime, ServiceCheckStatus::Uncertain);
    }

    #[test]
    fn extracts_platform_reported_regions_and_blocks() {
        let (st, reg, _) =
            evaluate_single_snapshot("youtube", 200, None, r#"{"countryCode":"HK"}"#);
        assert_eq!(st, ServiceCheckStatus::Available);
        assert_eq!(reg.as_deref(), Some("HK"));

        let (st_p, reg_p, _) =
            evaluate_single_snapshot("prime_video", 200, None, r#"{"currentTerritory":"SG"}"#);
        assert_eq!(st_p, ServiceCheckStatus::Available);
        assert_eq!(reg_p.as_deref(), Some("SG"));

        let (st_c, _, _) = evaluate_single_snapshot(
            "claude",
            302,
            Some("https://claude.ai/app-unavailable-in-region"),
            "",
        );
        assert_eq!(st_c, ServiceCheckStatus::RegionBlocked);

        let (st_g, _, _) = evaluate_single_snapshot(
            "google",
            200,
            None,
            "Our systems have detected unusual traffic",
        );
        assert_eq!(st_g, ServiceCheckStatus::Partial);

        let (st_t, reg_t, det_t) = evaluate_single_snapshot("chatgpt", 200, None, "fl=1\nloc=JP\n");
        assert_eq!(st_t, ServiceCheckStatus::Uncertain);
        assert_eq!(reg_t, None);
        assert!(det_t.unwrap_or_default().contains("JP"));

        let (st_blk, _, _) = evaluate_single_snapshot(
            "chatgpt",
            403,
            None,
            r#"{"error":{"code":"unsupported_country_region_territory"}}"#,
        );
        assert_eq!(st_blk, ServiceCheckStatus::RegionBlocked);

        let (st_cl_ok, _, _) =
            evaluate_single_snapshot("claude", 200, None, "<html>Claude login</html>");
        assert_eq!(st_cl_ok, ServiceCheckStatus::Partial);

        let (st_gh_bad, _, _) =
            evaluate_single_snapshot("github", 200, None, r#"{"message":"rate limit"}"#);
        assert_eq!(st_gh_bad, ServiceCheckStatus::Uncertain);

        let (st_sp, reg_sp, _) = evaluate_single_snapshot(
            "spotify",
            200,
            Some("https://open.spotify.com/hk-en/"),
            "<html>Spotify</html>",
        );
        assert_eq!(st_sp, ServiceCheckStatus::Available);
        assert_eq!(reg_sp.as_deref(), Some("HK"));

        assert!(find_service("steam").is_none());
    }

    #[tokio::test]
    async fn bounded_body_read_caps_oversized_response() {
        use std::io::Write;
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = std::thread::spawn(move || {
            if let Ok((mut s, _)) = listener.accept() {
                let body = vec![b'A'; 512 * 1024];
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(hdr.as_bytes());
                let _ = s.write_all(&body);
            }
        });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let resp = client
            .get(format!("http://{addr}/big"))
            .send()
            .await
            .unwrap();
        let (bytes, truncated) = read_bounded_body(resp, 4096).await.unwrap();
        assert_eq!(bytes.len(), 4096);
        assert!(truncated);
        let _ = srv.join();
    }
}
