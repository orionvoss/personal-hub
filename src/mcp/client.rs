//! Fixed-origin HTTPS, loopback HTTP for local dev, and finite read-tool mapping.
use super::{
    config::Config,
    schema::{self, envelope},
};
use serde_json::{Value, json};

type ReadRequest = (&'static str, String, Vec<(String, String)>, Option<String>);

pub(super) struct Client {
    http: reqwest::Client,
    origin: reqwest::Url,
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
                origin: config.origin()?,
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
        if !path.starts_with('/') || path.starts_with("//") || path.contains('\\') {
            return Err(Fault::local("invalid_adapter_request"));
        }
        let mut url = self.origin.clone();
        url.set_path(path);
        let mut request = self.http.request(method, url).query(query).header(
            "X-Personal-Hub-Sync-Protocol",
            crate::core::sync::PROTOCOL.to_string(),
        );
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

pub(super) fn read_request(name: &str, a: &Value) -> Result<ReadRequest, Fault> {
    let id = a["id"].as_str().unwrap_or("");
    let mut query = Vec::new();
    let mut method = "GET";
    let mut body = None;
    let path = match name {
        "material_get" => format!("/materials/entries/{id}"),
        "mail_get" => format!("/mail/objects/{id}"),
        "mail_message_content" => format!("/mail/messages/{id}/content"),
        "vault_status" => "/vault/status".into(),
        "conflict_get" => format!("/sync/conflicts/{id}"),
        "event_get" => format!("/events/{id}"),
        "todo_get" => format!("/todos/{id}"),
        "todo_series_get" => format!("/todo-series/{id}"),
        "project_get" => format!("/projects/{id}"),
        "series_get" => format!("/event-series/{id}"),
        "series_exceptions" => format!("/event-series/{id}/exceptions"),
        "series_instance_get" => format!("/event-series/{id}/instances/{}", a["position"]),
        "finance_get" => format!("/finance/entries/{id}"),
        "bill_period_get" => format!(
            "/finance/bills/{id}/periods/{}",
            a["month"].as_str().unwrap()
        ),
        "resolve_time" => {
            method = "POST";
            body = Some(a.to_string());
            "/calendar/resolve-time".into()
        }
        _ => {
            query = schema::query(a);
            match name {
                "material_list" => "/materials/entries",
                "mail_accounts" => "/mail/accounts",
                "mail_folders" => "/mail/folders",
                "mail_messages" => "/mail/messages",
                "mail_drafts" => "/mail/drafts",
                "mail_operations" => "/mail/operations",
                "conflict_list" => "/sync/conflicts",
                "calendar_query" => "/events",
                "todo_list" => "/todos",
                "todo_series_list" => "/todo-series",
                "todo_series_occurrences" => "/todo-series/occurrences",
                "project_list" => "/projects",
                "series_list" => "/event-series",
                "finance_accounts" => "/finance/accounts",
                "transaction_query" => "/finance/transactions",
                "finance_month" => "/finance/month",
                "finance_categories" => "/finance/categories",
                "bill_list" => "/finance/bills",
                "bill_periods" => "/finance/bill-periods",
                _ => return Err(Fault::local("unknown_tool")),
            }
            .into()
        }
    };
    Ok((method, path, query, body))
}
