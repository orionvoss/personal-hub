use super::{self as auth, Credential, context::ClientContext, login};
use crate::core::{
    http::{ApiError, Reply},
    storage::Database,
    sync,
};
use axum::{
    Json, Router,
    extract::{State, rejection::JsonRejection},
    http::{
        HeaderMap,
        header::{CACHE_CONTROL, HOST, ORIGIN, SET_COOKIE},
    },
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use std::sync::Arc;

pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/devices/me", get(device))
        .route("/auth/login", post(login))
        .route("/auth/session", get(session))
        .route("/auth/logout", post(logout))
        .route("/auth/client", post(client))
}
async fn login(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<login::Login>, JsonRejection>,
) -> Result<Response, ApiError> {
    let Json(body) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
    if !same_origin(&headers) || headers.get("x-personal-hub-login").is_none_or(|v| v != "1") {
        return Err(ApiError::unauthorized());
    }
    let program = body.program;
    let session = login::login(db, body).await?;
    let mut data = json!({"authenticated":true,"client":session.client,"csrf":session.csrf});
    if program {
        data["session_token"] = json!(session.token);
        Ok(response(data, None))
    } else {
        Ok(response(data, Some(cookie(&session.token, false))))
    }
}
async fn session(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let credential = Credential::discovery(&headers)?;
    let digest = credential.digest;
    auth::authorized(db, credential, move |tx, device| {
        let csrf: String = tx.query_row(
            "SELECT csrf FROM owner_sessions WHERE token_hash=?1",
            [digest.as_slice()],
            |row| row.get(0),
        )?;
        Ok(response(json!({"authenticated":true,"csrf":csrf,"device":device,"sync_protocol":sync::PROTOCOL}), None))
    }).await
}
async fn logout(State(db): State<Arc<Database>>, headers: HeaderMap) -> Result<Response, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    let digest = credential.digest;
    auth::authorized(db, credential, move |tx, _| {
        tx.execute(
            "UPDATE owner_sessions SET revoked=1 WHERE token_hash=?1",
            [digest.as_slice()],
        )?;
        Ok(response(json!({"logged_out":true}), Some(cookie("", true))))
    })
    .await
}
async fn client(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<Option<ClientContext>>, JsonRejection>,
) -> Result<Response, ApiError> {
    let Json(input) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
    let credential = Credential::from_headers(&headers)?;
    if credential.program {
        return Err(ApiError::bad_request("browser_session_required"));
    }
    let context = ClientContext::resolve(input)?;
    auth::authorized(db, credential, move |tx, _| {
        context.register(tx)?;
        Ok(response(json!({"client":context}), None))
    })
    .await
}

async fn device(
    State(database): State<Arc<Database>>,
    headers: HeaderMap,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(database, credential, |_, device| {
        let mut body = json!(device);
        body["sync_protocol"] = json!(sync::PROTOCOL);
        Ok(Reply::ok(body))
    })
    .await
}

fn same_origin(headers: &HeaderMap) -> bool {
    let Some(host) = headers.get(HOST).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let Ok(url) = reqwest::Url::parse(&format!("http://{host}")) else {
        return false;
    };
    let loopback = url.host_str().is_some_and(|h| {
        h == "localhost"
            || h.trim_matches(['[', ']'])
                .parse::<std::net::IpAddr>()
                .is_ok_and(|v| v.is_loopback())
    });
    let configured = std::env::var("PERSONAL_HUB_PUBLIC_ORIGIN").ok();
    let target = configured.as_deref().unwrap_or("");
    if !loopback
        && !(target.starts_with("https://")
            && reqwest::Url::parse(target).is_ok_and(|u| u.host_str() == url.host_str()))
    {
        return false;
    }
    if headers.get_all(ORIGIN).iter().count() > 1 {
        return false;
    }
    match headers.get(ORIGIN).and_then(|v| v.to_str().ok()) {
        Some(origin) => {
            origin == format!("http://{host}") && loopback
                || (!target.is_empty() && origin == target)
        }
        None => headers
            .get("x-personal-hub-login")
            .is_some_and(|v| v == "1"),
    }
}
fn cookie(token: &str, clear: bool) -> String {
    let secure =
        std::env::var("PERSONAL_HUB_PUBLIC_ORIGIN").is_ok_and(|v| v.starts_with("https://"));
    format!(
        "{}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}{}",
        if secure {
            "__Host-phub_session"
        } else {
            "phub_session"
        },
        if clear { 0 } else { login::BROWSER_MAX_AGE },
        if secure { "; Secure" } else { "" }
    )
}
fn response(body: Value, session_cookie: Option<String>) -> Response {
    let mut response = ([(CACHE_CONTROL, "no-store")], Json(body)).into_response();
    if let Some(cookie) = session_cookie {
        response
            .headers_mut()
            .insert(SET_COOKIE, cookie.parse().expect("generated cookie"));
    }
    response
}
