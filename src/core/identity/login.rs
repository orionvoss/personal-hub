use super::{Credential, digest, password};
use crate::core::{http::ApiError, storage::Database};
use axum::{
    Json,
    http::{
        HeaderMap,
        header::{HOST, ORIGIN, SET_COOKIE},
    },
    response::{IntoResponse, Response},
};
use rusqlite::{OptionalExtension, TransactionBehavior};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use subtle::ConstantTimeEq;
use tokio::sync::Semaphore;

static HASH_WORKERS: Semaphore = Semaphore::const_new(2);
pub(super) fn same_origin(headers: &HeaderMap) -> bool {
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
pub(super) fn cookie(token: &str, clear: bool) -> String {
    let secure =
        std::env::var("PERSONAL_HUB_PUBLIC_ORIGIN").is_ok_and(|v| v.starts_with("https://"));
    format!(
        "{}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}{}",
        if secure {
            "__Host-phub_session"
        } else {
            "phub_session"
        },
        if clear { 0 } else { 2592000 },
        if secure { "; Secure" } else { "" }
    )
}
pub(super) fn response(body: Value, session_cookie: Option<String>) -> Response {
    let mut response = (
        [(axum::http::header::CACHE_CONTROL, "no-store")],
        Json(body),
    )
        .into_response();
    if let Some(cookie) = session_cookie {
        response
            .headers_mut()
            .insert(SET_COOKIE, cookie.parse().expect("generated cookie"));
    }
    response
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ClientContext {
    pub id: String,
    pub secret: String,
}
pub(super) async fn client(
    database: Arc<Database>,
    headers: HeaderMap,
    context: Option<ClientContext>,
) -> Result<Response, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    if credential.program {
        return Err(ApiError::bad_request("browser_session_required"));
    }
    let context = context.unwrap_or(ClientContext {
        id: password::random().map_err(|_| ApiError::internal())?,
        secret: password::random().map_err(|_| ApiError::internal())?,
    });
    if !super::valid_id(&context.id) || !crate::core::sync::valid_generation(&context.secret) {
        return Err(ApiError::bad_request("invalid_client_context"));
    }
    super::authorized(database,credential,move |tx,_|{
        let hash=digest(&format!("client-v1\0{}\0{}",context.id,context.secret));
        let existing=tx.query_row("SELECT token_hash,revoked FROM devices WHERE id=?1",[&context.id],|r|Ok((r.get::<_,Vec<u8>>(0)?,r.get::<_,bool>(1)?))).optional()?;
        if let Some((old,revoked))=existing {if revoked||!bool::from(old.as_slice().ct_eq(&hash)){return Err(ApiError::conflict("client_context_unavailable"));}}
        else {tx.execute("INSERT INTO devices(id,token_hash,baseline_required) SELECT ?1,?2,restored_from_generation IS NOT NULL FROM sync_history WHERE singleton=1",rusqlite::params![context.id,hash.as_slice()])?;}
        Ok(response(json!({"client":{"id":context.id,"secret":context.secret}}),None))
    }).await
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Login {
    username: String,
    password: String,
    #[serde(default)]
    client: Option<ClientContext>,
    #[serde(default)]
    program: bool,
}
pub(super) async fn login(
    database: Arc<Database>,
    headers: HeaderMap,
    input: Login,
) -> Result<Response, ApiError> {
    if !same_origin(&headers) || headers.get("x-personal-hub-login").is_none_or(|v| v != "1") {
        return Err(ApiError::unauthorized());
    }
    if !password::valid_username(&input.username) || input.password.len() > 1024 {
        return Err(ApiError::unauthorized());
    }
    let _permit = HASH_WORKERS
        .try_acquire()
        .map_err(|_| ApiError::limited())?;
    let account=database.call("reserve login attempt",|c|{
        let tx=c.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let now=password::now();
        tx.execute("UPDATE owner_login_limit SET attempts=CASE WHEN window_start<=?1-60 THEN 1 ELSE attempts+1 END,window_start=CASE WHEN window_start<=?1-60 THEN ?1 ELSE window_start END",[now])?;
        let attempts:i64=tx.query_row("SELECT attempts FROM owner_login_limit WHERE singleton=1",[],|r|r.get(0))?;
        let account=tx.query_row("SELECT username,salt,verifier,epoch FROM owner_account WHERE singleton=1",[],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Vec<u8>>(1)?,r.get::<_,Vec<u8>>(2)?,r.get::<_,i64>(3)?))).optional()?;
        tx.commit()?;
        Ok((attempts,account))
    }).await.map_err(|_|ApiError::internal())?;
    if account.0 > 30 {
        return Err(ApiError::limited());
    }
    let Some((username, salt, verifier, epoch)) = account.1 else {
        return Err(ApiError::unauthorized());
    };
    let matches = tokio::task::spawn_blocking(move || {
        let actual = password::derive(&input.password, &salt).map_err(|_| ApiError::internal())?;
        Ok::<_, ApiError>((
            bool::from(actual.as_slice().ct_eq(&verifier))
                & bool::from(username.as_bytes().ct_eq(input.username.as_bytes())),
            input.client,
            input.program,
        ))
    })
    .await
    .map_err(|_| ApiError::internal())??;
    if !matches.0 {
        return Err(ApiError::unauthorized());
    }
    let program = matches.2;
    let id = password::random().map_err(|_| ApiError::internal())?;
    let secret = password::random().map_err(|_| ApiError::internal())?;
    let (id, secret) = matches.1.map(|c| (c.id, c.secret)).unwrap_or((id, secret));
    if !super::valid_id(&id) || !crate::core::sync::valid_generation(&secret) {
        return Err(ApiError::bad_request("invalid_client_context"));
    }
    let token = format!(
        "phub2.{id}.{}",
        password::random().map_err(|_| ApiError::internal())?
    );
    let csrf = password::random().map_err(|_| ApiError::internal())?;
    let token_out = token.clone();
    let csrf_out = csrf.clone();
    let id_out = id.clone();
    let secret_out = secret.clone();
    database.call("complete owner login",move |c|{
        let tx=c.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let action=(||->Result<(),ApiError>{
            let current:i64=tx.query_row("SELECT epoch FROM owner_account WHERE singleton=1",[],|r|r.get(0))?;
            if current!=epoch {return Err(ApiError::unauthorized());}
            let existing=tx.query_row("SELECT token_hash,revoked FROM devices WHERE id=?1",[&id],|r|Ok((r.get::<_,Vec<u8>>(0)?,r.get::<_,bool>(1)?))).optional()?;
            let client_hash=digest(&format!("client-v1\0{id}\0{secret}"));
            if let Some((stored,revoked))=existing {
                if revoked || !bool::from(stored.as_slice().ct_eq(&client_hash)) {return Err(ApiError::conflict("client_context_unavailable"));}
            }else{
                tx.execute("INSERT INTO devices(id,token_hash,baseline_required) SELECT ?1,?2,restored_from_generation IS NOT NULL FROM sync_history WHERE singleton=1",rusqlite::params![&id,client_hash.as_slice()])?;
            }
            let now=password::now();
            tx.execute("INSERT INTO owner_sessions(token_hash,client_id,epoch,program,csrf,created_at,last_seen,expires_at) VALUES(?1,?2,?3,?4,?5,?6,?6,?7)",rusqlite::params![digest(&token).as_slice(),id,epoch,program,csrf,now,now+if program{7776000}else{2592000}])?;
            Ok(())
        })();
        if action.is_ok(){tx.commit()?;} Ok(action)
    }).await.map_err(|_|ApiError::internal())??;
    let mut body =
        json!({"authenticated":true,"client":{"id":id_out,"secret":secret_out},"csrf":csrf_out});
    if program {
        body["session_token"] = json!(token_out);
    }
    Ok(response(
        body,
        if program {
            None
        } else {
            Some(cookie(&token_out, false))
        },
    ))
}
pub(super) async fn session(
    database: Arc<Database>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let credential = Credential::discovery(&headers)?;
    let digest = credential.digest;
    super::authorized(database,credential,move |tx,device|{
        let csrf:String=tx.query_row("SELECT csrf FROM owner_sessions WHERE token_hash=?1",[digest.as_slice()],|r|r.get(0))?;
        Ok(response(json!({"authenticated":true,"csrf":csrf,"device":device,"sync_protocol":crate::core::sync::PROTOCOL}),None))
    }).await
}
pub(super) async fn logout(
    database: Arc<Database>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    let digest = credential.digest;
    super::authorized(database, credential, move |tx, _| {
        tx.execute(
            "UPDATE owner_sessions SET revoked=1 WHERE token_hash=?1",
            [digest.as_slice()],
        )?;
        Ok(response(json!({"logged_out":true}), Some(cookie("", true))))
    })
    .await
}
