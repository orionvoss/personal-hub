#[path = "../../src/core/identity/key.rs"]
mod key;
use crate::Result;
use reqwest::{Client, Method};
use serde_json::{Value, json};
use std::time::Duration;

pub fn client() -> Result<Client> {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .timeout(Duration::from_secs(30))
        .pool_max_idle_per_host(4)
        .build()
        .map_err(|_| "http_client_failed")
}

pub struct Response {
    pub body: Value,
    pub bytes: Vec<u8>,
}

async fn receive(request: reqwest::RequestBuilder) -> Result<Response> {
    let mut response = request.send().await.map_err(|_| "http_transport_failed")?;
    if response.status() != reqwest::StatusCode::OK {
        return Err("unexpected_http_status");
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "http_body_failed")? {
        if bytes.len() + chunk.len() > 64 * 1024 * 1024 {
            return Err("response_limit_exceeded");
        }
        bytes.extend_from_slice(&chunk);
    }
    let body = serde_json::from_slice(&bytes).map_err(|_| "invalid_response_json")?;
    Ok(Response { body, bytes })
}

// Tokens only live in memory and are never included in errors or measurements.
pub struct Api {
    client: Client,
    origin: String,
    token: String,
    generation: String,
    pub protocol: i64,
}

impl Api {
    pub async fn login(client: &Client, origin: &str, key: &str) -> Result<Self> {
        let login = receive(
            client
                .post(format!("{origin}/auth/login"))
                .header("X-Personal-Hub-Login", "1")
                .header("Origin", origin)
                .json(&json!({"auth_key":key::auth_key(key),"program":true})),
        )
        .await?;
        let token = login.body["session_token"]
            .as_str()
            .ok_or("missing_session")?
            .to_owned();
        let me = receive(
            client
                .get(format!("{origin}/auth/context"))
                .bearer_auth(&token),
        )
        .await?;
        Ok(Self {
            client: client.clone(),
            origin: origin.into(),
            token,
            generation: me.body["sync_generation"]
                .as_str()
                .ok_or("missing_generation")?
                .into(),
            protocol: me.body["sync_protocol"]
                .as_i64()
                .ok_or("missing_protocol")?,
        })
    }

    pub async fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Response> {
        // All callers use fixed local paths and synthetic ASCII identifiers.
        if !path.starts_with('/') || path.starts_with("//") {
            return Err("invalid_local_path");
        }
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.origin))
            .bearer_auth(&self.token)
            .header("X-Personal-Hub-Sync-Protocol", self.protocol.to_string())
            .header("X-Personal-Hub-Generation", &self.generation);
        if let Some(body) = body {
            request = request.json(body);
        }
        receive(request).await
    }

    pub async fn get(&self, path: &str) -> Result<Response> {
        self.request(Method::GET, path, None).await
    }
    pub async fn post(&self, path: &str, body: &Value) -> Result<Response> {
        self.request(Method::POST, path, Some(body)).await
    }
}
