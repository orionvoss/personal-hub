//! Fixed-origin HTTP only. Redirects, proxies, automatic retries and TLS are off.
use super::{config::Config, schema::envelope};
use serde_json::{Value, json};

pub(super) struct Client {
    http: reqwest::Client,
    base: String,
}
pub(super) struct Fault {
    pub code: String,
    pub status: Option<u16>,
    pub data: Value,
}
impl Fault {
    pub fn local(code: &str) -> Self {
        Self {
            code: code.into(),
            status: None,
            data: Value::Null,
        }
    }
    pub fn result(&self, outcome: &str) -> Value {
        envelope(
            outcome,
            &format!(
                "操作未获成功确认：{}。冲突请重读；未知结果仅重试原请求。",
                self.code
            ),
            self.data.clone(),
            Some(&self.code),
        )
    }
    pub fn terminal(&self) -> bool {
        self.status == Some(401)
            || matches!(
                self.code.as_str(),
                "sync_generation_mismatch" | "sync_protocol_upgrade_required"
            )
    }
}

impl Client {
    pub fn new(config: &Config) -> Result<(Self, String), String> {
        let (http, binding) = config.client()?;
        Ok((
            Self {
                http,
                base: config.service_url.trim_end_matches('/').into(),
            },
            binding,
        ))
    }
    pub async fn request(
        &self,
        method: &str,
        path: &str,
        query: &[(String, String)],
        body: Option<&str>,
        generation: Option<&str>,
    ) -> Result<Value, Fault> {
        let method = method
            .parse::<reqwest::Method>()
            .map_err(|_| Fault::local("invalid_adapter_request"))?;
        let mut request = self
            .http
            .request(method, format!("{}{path}", self.base))
            .query(query)
            .header("X-Personal-Hub-Sync-Protocol", "8");
        if let Some(generation) = generation {
            request = request.header("X-Personal-Hub-Generation", generation);
        }
        if let Some(body) = body {
            request = request
                .header("Content-Type", "application/json")
                .body(body.to_owned());
        }
        let mut response = request
            .send()
            .await
            .map_err(|_| Fault::local("service_unavailable"))?;
        let status = response.status().as_u16();
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| Fault::local("response_unavailable"))?
        {
            if bytes.len() + chunk.len() > 64 * 1024 * 1024 {
                return Err(Fault::local("response_too_large"));
            }
            bytes.extend_from_slice(&chunk);
        }
        let data: Value =
            serde_json::from_slice(&bytes).map_err(|_| Fault::local("invalid_service_response"))?;
        if !data.is_object() {
            return Err(Fault::local("invalid_service_response"));
        }
        if (200..300).contains(&status) {
            return Ok(data);
        }
        let code = data["error"]
            .as_str()
            .filter(|s| s.len() <= 96 && s.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'))
            .unwrap_or("service_error")
            .to_owned();
        Err(Fault {
            code,
            status: Some(status),
            data: json!({"http_status":status,"response":data}),
        })
    }
}
