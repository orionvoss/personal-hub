//! Service catalog and pure response-classification rules (zero network I/O).

use crate::protocol::ServiceCheckStatus;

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

/// 16 services across AI, Streaming, Music, Social, and Other (Steam excluded).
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
pub(super) struct HttpSnapshot {
    pub(super) status: u16,
    pub(super) location: Option<String>,
    pub(super) body: String,
    pub(super) headers: Vec<(String, String)>,
}

fn is_valid_country_code(code: &str) -> bool {
    code.len() == 2 && code.bytes().all(|b| b.is_ascii_uppercase())
}

pub(super) fn extract_quoted_field(body: &str, key: &str) -> Option<String> {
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

pub(super) fn extract_trace_loc(body: &str) -> Option<String> {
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

pub(super) fn extract_locale_region(location: &str, cc_first: bool) -> Option<String> {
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

pub(super) fn openai_api_region_blocked(body_lower: &str) -> bool {
    body_lower.contains("unsupported_country")
        || body_lower.contains("unsupported_country_region_territory")
        || body_lower.contains("country is not supported")
        || body_lower.contains("not available in your country")
}

pub(super) fn openai_api_auth_ok(status: u16, body_lower: &str) -> bool {
    status == 401
        && (body_lower.contains("invalid_request_error")
            || body_lower.contains("didn't provide an api key")
            || body_lower.contains("missing bearer")
            || body_lower.contains("incorrect api key"))
}

pub(super) fn has_cf_challenge(snap: &HttpSnapshot, lower: &str) -> bool {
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
    evaluate(service_id, &snap)
}
pub(super) fn evaluate(
    service_id: &str,
    snap: &HttpSnapshot,
) -> (ServiceCheckStatus, Option<String>, Option<String>) {
    let body = snap.body.as_str();
    let lower = snap.body.to_ascii_lowercase();
    if has_cf_challenge(snap, &lower) {
        return (
            ServiceCheckStatus::Uncertain,
            None,
            Some("触发风控质询".into()),
        );
    }
    match service_id {
        "chatgpt" => {
            if openai_api_region_blocked(&lower) {
                return (
                    ServiceCheckStatus::RegionBlocked,
                    extract_quoted_field(body, "country"),
                    Some("平台明确返回地区不支持".to_owned()),
                );
            }
            if snap.status == 403 || has_cf_challenge(snap, &lower) {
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
            if has_cf_challenge(snap, &lower) || snap.status == 403 {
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
            if has_cf_challenge(snap, &lower) || snap.status == 403 {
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
            if snap.status == 200
                && lower.contains("instagram")
                && (lower.contains("/accounts/login") || lower.contains("static.cdninstagram.com"))
            {
                return (
                    ServiceCheckStatus::Partial,
                    None,
                    Some("公开入口可达，未验证登录态".to_owned()),
                );
            }
            (
                ServiceCheckStatus::Uncertain,
                None,
                Some(format!("HTTP {}", snap.status)),
            )
        }
        "x" => {
            if has_cf_challenge(snap, &lower) || snap.status == 403 {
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
