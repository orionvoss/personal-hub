//! Controlled internet service availability & platform-reported region checks.
//!
//! Strictly avoids:
//! - Steam checks
//! - Treating bare HTTP 200 as available
//! - Substituting IP geolocation for platform-detected region
//! - Automated logins, paid playback, or CAPTCHA/restriction bypasses

mod rules;

use rules::{
    HttpSnapshot, extract_locale_region, extract_quoted_field, extract_trace_loc, has_cf_challenge,
    openai_api_auth_ok, openai_api_region_blocked,
};
pub use rules::{
    SERVICES, ServiceDef, default_enabled_service_ids, evaluate_single_snapshot, find_service,
};

use crate::{
    loopback_test_enabled, parse_loopback_http_url,
    protocol::{ServiceCheckResult, ServiceCheckStatus},
    read_bounded_body,
};
use std::{collections::BTreeSet, sync::Arc, time::Duration};
use tokio::sync::{Semaphore, watch};

const REQ_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_BODY_BYTES: usize = 1024 * 1024;
const MAX_CONCURRENCY: usize = 6;
const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

fn shared_client(ip_version: u8) -> Result<&'static reqwest::Client, String> {
    crate::public_ip::shared_family_client(ip_version == 6)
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
    let resp = client
        .get(url)
        .timeout(REQ_TIMEOUT)
        .header(reqwest::header::USER_AGENT, UA)
        .header(reqwest::header::ACCEPT_LANGUAGE, "en-US,en;q=0.9")
        .send()
        .await
        .map_err(crate::public_ip::request_error)?;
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

async fn check_chatgpt(
    client: &reqwest::Client,
    checked_at: i64,
    ip_version: u8,
) -> ServiceCheckResult {
    let web_url = service_url("chatgpt", "https://chatgpt.com/");
    let api_url = service_url("chatgpt_api", "https://api.openai.com/v1/models");
    let trace_url = service_url("chatgpt_trace", "https://chatgpt.com/cdn-cgi/trace");

    let (web, api, trace_res) = tokio::join!(
        fetch_snapshot(client, &web_url),
        fetch_snapshot(client, &api_url),
        fetch_snapshot(client, &trace_url),
    );
    let edge_loc = trace_res
        .ok()
        .filter(|s| s.status == 200)
        .and_then(|s| extract_trace_loc(&s.body));
    let edge_note = edge_loc
        .as_deref()
        .map(|c| format!("（边缘 trace: {c}，仅作路由参考）"))
        .unwrap_or_default();

    let web_lower = web.as_ref().ok().map(|s| s.body.to_ascii_lowercase());
    let api_lower = api.as_ref().ok().map(|s| s.body.to_ascii_lowercase());

    let web_blocked = web_lower.as_deref().is_some_and(openai_api_region_blocked);
    let api_blocked = api_lower.as_deref().is_some_and(openai_api_region_blocked);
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
        .ok()
        .zip(api_lower.as_deref())
        .is_some_and(|(s, lower)| openai_api_auth_ok(s.status, lower));
    let web_ok = web
        .as_ref()
        .ok()
        .zip(web_lower.as_deref())
        .is_some_and(|(s, lower)| {
            s.status == 200
                && !has_cf_challenge(s, lower)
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
    let non_orig_lower = non_orig.body.to_ascii_lowercase();
    if non_orig.status == 200
        && !non_orig_lower.contains("notavailable")
        && non_orig_lower.contains("netflix")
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

    let (status, region, detail) = rules::evaluate(def.id, &snap);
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
    let mut targets: Vec<(&'static ServiceDef, u8)> = SERVICES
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

    if targets.iter().any(|(_, v)| *v == 6) && crate::public_ip::skip_ipv6() {
        targets.retain(|(_, v)| *v != 6);
    }
    let need_v4 = targets.iter().any(|(_, v)| *v == 4);
    let need_v6 = targets.iter().any(|(_, v)| *v == 6);
    let client_v4 = if need_v4 { shared_client(4).ok() } else { None };
    let client_v6 = if need_v6 { shared_client(6).ok() } else { None };
    let sem = Arc::new(Semaphore::new(MAX_CONCURRENCY));
    let mut handles = Vec::new();

    for (def, ip_version) in targets {
        let sem = Arc::clone(&sem);
        let mut cancel = cancel.clone();
        let client = if ip_version == 6 {
            client_v6
        } else {
            client_v4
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
            tokio::select!{_=cancel.changed()=>None,result=check_single(def,client,ip_version)=>Some(result)}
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

#[tokio::test]
async fn service_uses_real_ipv6_socket() {
    use std::io::{Read, Write};
    let socket = std::net::TcpListener::bind("[::1]:0").unwrap();
    let url = format!("http://localhost:{}/", socket.local_addr().unwrap().port());
    let peer = std::thread::spawn(move || {
        let (mut stream, peer) = socket.accept().unwrap();
        assert!(peer.is_ipv6());
        let mut buf = [0; 1024];
        assert!(stream.read(&mut buf).unwrap() > 0);
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok").unwrap();
    });
    let result = fetch_snapshot(
        &crate::public_ip::family_client(true, REQ_TIMEOUT, UA).unwrap(),
        &url,
    )
    .await
    .unwrap();
    assert_eq!(result.status, 200);
    peer.join().unwrap();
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

#[tokio::test]
async fn english_headers_challenge_and_large_page() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let peer = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0; 4096];
        let n = stream.read(&mut buf).unwrap();
        assert!(
            String::from_utf8_lossy(&buf[..n])
                .to_ascii_lowercase()
                .contains("accept-language: en-us")
        );
        let body = " ".repeat(300000) + "instagram /accounts/login/";
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nCF-Mitigated: challenge\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });
    let mut snap = fetch_snapshot(
        &reqwest::Client::builder().no_proxy().build().unwrap(),
        &url,
    )
    .await
    .unwrap();
    assert_eq!(
        rules::evaluate("instagram", &snap).0,
        ServiceCheckStatus::Uncertain
    );
    snap.headers.clear();
    assert_eq!(
        rules::evaluate("instagram", &snap).0,
        ServiceCheckStatus::Partial
    );
    peer.join().unwrap();
}
