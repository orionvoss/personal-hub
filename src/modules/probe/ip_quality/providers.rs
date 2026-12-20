//! Anonymous network metadata only.
use super::SourceResult;
use probe_core::{parse_loopback_http_url, read_bounded_body};
use serde_json::{Value, json};

fn failed_result(source: &str, status: &str, error: String) -> SourceResult {
    SourceResult {
        source: source.into(),
        status: status.into(),
        payload: json!({}),
        error: Some(error),
    }
}

fn extract_provider_fields(source: &str, data: &Value, ip: &str) -> SourceResult {
    let invalid = || failed_result(source, "failed", "响应无效或地址不匹配".into());
    if data["ip"]
        .as_str()
        .and_then(|s| s.parse::<std::net::IpAddr>().ok())
        != ip.parse().ok()
        || (source == "ipwho_is" && data["success"] != true)
        || !data["error"].is_null()
    {
        return invalid();
    }
    let mut payload = json!({});
    let text = |v: &Value| {
        v.as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    for key in ["country", "region", "city"] {
        if let Some(value) = text(&data[key]) {
            payload[key] = json!(value);
        }
    }
    let (asn, org) = if source == "ipapi_is" {
        if let Some(bogon) = data["is_bogon"].as_bool() {
            payload["is_bogon"] = json!(bogon);
        }
        if let Some(host) = text(&data["hostname"]) {
            payload["ptr"] = json!(host);
        }
        let mut parts = data["asn"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .splitn(2, ' ');
        let number = parts
            .next()
            .and_then(|s| s.trim_start_matches("AS").parse::<u32>().ok());
        (
            number,
            text(&data["company"]).or_else(|| parts.next().map(str::to_owned)),
        )
    } else {
        let c = &data["connection"];
        (
            c["asn"].as_u64().and_then(|v| u32::try_from(v).ok()),
            text(&c["org"]).or_else(|| text(&c["isp"])),
        )
    };
    if let Some(number) = asn.filter(|n| *n > 0) {
        payload["asn"] = json!(number);
    }
    if let Some(org) = org {
        payload["org"] = json!(org);
    }
    if payload == json!({}) {
        return invalid();
    }
    SourceResult {
        source: source.into(),
        status: "ok".into(),
        payload,
        error: None,
    }
}

pub(super) async fn query_provider(
    client: &reqwest::Client,
    def: &str,
    ip: &str,
    mock_base: Option<&str>,
) -> SourceResult {
    let req = if let Some(base) = mock_base {
        let Ok(mut url) = parse_loopback_http_url(base) else {
            return failed_result(def, "failed", "无效测试地址".into());
        };
        url.set_path(&format!("/ip/{def}/{ip}"));
        client.get(url)
    } else if def == "ipapi_is" {
        client.get("https://api.ipapi.is/").query(&[("q", ip)])
    } else {
        client.get(format!("https://ipwho.is/{ip}"))
    };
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
    extract_provider_fields(def, &parsed, ip)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn anonymous_metadata_preserves_false_and_rejects_errors() {
        let ip = "8.8.8.8";
        let a = extract_provider_fields(
            "ipapi_is",
            &json!({"ip":ip,"is_bogon":false,"asn":"AS15169 Google LLC","company":null}),
            ip,
        );
        assert_eq!(
            a.payload,
            json!({"asn":15169,"org":"Google LLC","is_bogon":false})
        );
        let b = extract_provider_fields(
            "ipwho_is",
            &json!({"ip":ip,"success":true,"connection":{"asn":15169,"org":"Google"}}),
            ip,
        );
        assert_eq!(b.payload, json!({"asn":15169,"org":"Google"}));
        assert_eq!(
            extract_provider_fields("ipwho_is", &json!({"ip":ip,"success":false}), ip).status,
            "failed"
        );
    }
}
