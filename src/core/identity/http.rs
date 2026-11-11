use super::{
    self as auth, Credential, context::ClientContext, credentials::browser_cookie_name, login,
};
use crate::core::{
    http::{ApiError, Reply},
    storage::Database,
    sync,
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State, rejection::JsonRejection},
    http::{
        HeaderMap,
        header::{CACHE_CONTROL, HOST, ORIGIN, SET_COOKIE},
        uri::Authority,
    },
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use std::sync::Arc;

pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/devices/me", get(device))
        .route(
            "/auth/login",
            post(login).layer(DefaultBodyLimit::max(1024)),
        )
        .route("/auth/session", get(session))
        .route("/auth/logout", post(logout))
        .route("/auth/client", post(client))
}
async fn login(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<login::Login>, JsonRejection>,
) -> Result<Response, ApiError> {
    let mut markers = headers.get_all("x-personal-hub-login").iter();
    if markers.next().is_none_or(|v| v != "1") || markers.next().is_some() {
        return Err(ApiError::unauthorized());
    }
    let Json(body) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
    let program = body.program;
    if !same_origin(&headers, program) {
        return Err(ApiError::unauthorized());
    }
    let session = login::login(db, body).await?;
    let mut data = json!({"authenticated":true,"client":session.client,"csrf":session.csrf});
    if !session.sync_scope.is_all() {
        data["sync_scope"] = json!(session.sync_scope);
        data["module_sync_protocol"] = json!(sync::MODULE_PROTOCOL);
    }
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
        let mut body = json!({"authenticated":true,"csrf":csrf,"device":device,"sync_protocol":sync::PROTOCOL});
        if !device.sync_scope.is_all() {
            body["module_sync_protocol"] = json!(sync::MODULE_PROTOCOL);
        }
        Ok(response(body, None))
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
        context.register(tx, super::Scope::All)?;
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
        if !device.sync_scope.is_all() {
            body["module_sync_protocol"] = json!(sync::MODULE_PROTOCOL);
        }
        Ok(Reply::ok(body))
    })
    .await
}

fn same_origin(headers: &HeaderMap, program: bool) -> bool {
    let mut hosts = headers.get_all(HOST).iter();
    let Some(host) = hosts.next().and_then(|v| v.to_str().ok()) else {
        return false;
    };
    if hosts.next().is_some() || host.contains('@') {
        return false;
    }
    let mut origins = headers.get_all(ORIGIN).iter();
    let origin = origins.next();
    if origins.next().is_some()
        || headers
            .get("sec-fetch-site")
            .is_some_and(|v| v == "cross-site")
    {
        return false;
    }
    if let Ok(public) = std::env::var("PERSONAL_HUB_PUBLIC_ORIGIN") {
        return public.strip_prefix("https://") == Some(host)
            && origin.is_some_and(|value| value == public.as_str());
    }
    let Ok(authority) = host.parse::<Authority>() else {
        return false;
    };
    let hostname = authority.host().trim_matches(['[', ']']);
    let loopback = hostname.eq_ignore_ascii_case("localhost")
        || hostname
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    loopback && origin.map_or(program, |value| value == format!("http://{host}").as_str())
}
fn cookie(token: &str, clear: bool) -> String {
    let name = browser_cookie_name();
    format!(
        "{name}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}{}",
        if clear { 0 } else { login::BROWSER_MAX_AGE },
        if name.starts_with("__Host-") {
            "; Secure"
        } else {
            ""
        }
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
