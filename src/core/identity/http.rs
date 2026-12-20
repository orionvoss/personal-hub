//! HTTP login, session discovery, logout, client context registration and device inspection.
use super::{
    self as auth, Credential, Scope,
    auth::{browser_cookie_name, proof_digest},
    digest, now, random_hex, valid_id,
};
use crate::core::{
    config::{self, Origins},
    dates,
    http::{ApiError, Reply},
    storage::Database,
    sync::{self, valid_generation},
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
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use subtle::ConstantTimeEq;
use tokio::sync::Semaphore;

static LOGIN_WORKERS: Semaphore = Semaphore::const_new(2);
const BROWSER_MAX_AGE: i64 = 2_592_000;
const PROGRAM_MAX_AGE: i64 = 7_776_000;

/// A recovery proof selects a sync identity after owner authentication.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ClientContext {
    pub id: String,
    secret: String,
}

impl ClientContext {
    fn resolve(input: Option<Self>) -> Result<Self, ApiError> {
        let context = match input {
            Some(context) => context,
            None => Self {
                id: random_hex().map_err(|_| ApiError::internal())?,
                secret: random_hex().map_err(|_| ApiError::internal())?,
            },
        };
        if !valid_id(&context.id) || !valid_generation(&context.secret) {
            return Err(ApiError::bad_request("invalid_client_context"));
        }
        Ok(context)
    }

    fn register(&self, tx: &Transaction<'_>, scope: Scope) -> Result<(), ApiError> {
        let proof = proof_digest(&self.id, &self.secret).ok_or_else(ApiError::internal)?;
        let existing = tx
            .query_row(
                "SELECT token_hash, revoked, sync_scope FROM devices WHERE id=?1",
                [&self.id],
                |row| {
                    Ok((
                        row.get::<_, Vec<u8>>(0)?,
                        row.get::<_, bool>(1)?,
                        row.get::<_, Scope>(2)?,
                    ))
                },
            )
            .optional()?;
        if let Some((stored, revoked, original_scope)) = existing {
            if revoked || !bool::from(stored.as_slice().ct_eq(&proof)) {
                return Err(ApiError::conflict("client_context_unavailable"));
            }
            if original_scope != scope {
                return Err(ApiError::conflict("sync_scope_mismatch"));
            }
        } else {
            tx.execute(
                "INSERT INTO devices(id,token_hash,baseline_required,sync_scope,baseline_target)
                 SELECT ?1,?2,(?3!='all' OR restored_from_generation IS NOT NULL),?3,
                   CASE WHEN ?3='all' THEN 0 ELSE (SELECT coalesce(max(sequence),0) FROM sync_changes) END
                 FROM sync_history WHERE singleton=1",
                params![&self.id, proof.as_slice(), scope.as_str()],
            )?;
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LoginRequest {
    auth_key: String,
    #[serde(default)]
    client: Option<ClientContext>,
    #[serde(default)]
    program: bool,
    #[serde(default)]
    sync_scope: Scope,
}

struct LoginSession {
    time_zone: chrono_tz::Tz,
    client: ClientContext,
    token: String,
    csrf: String,
    sync_scope: Scope,
    renewed_entry: bool,
}

// Exchange the derived login credential for a revocable session.
async fn exchange_login(
    database: Arc<Database>,
    input: LoginRequest,
    entry_hash: Option<[u8; 32]>,
) -> Result<LoginSession, ApiError> {
    if !input.sync_scope.is_all() && !input.program {
        return Err(ApiError::bad_request(
            "module_sync_requires_program_session",
        ));
    }
    let permit = LOGIN_WORKERS
        .try_acquire()
        .map_err(|_| ApiError::limited())?;
    database
        .call("exchange owner access key", move |connection| {
            let _permit = permit;
            let now = now();
            let has_entry = if let Some(hash) = entry_hash {
                let exists: Option<i64> = connection
                    .query_row(
                        "SELECT id FROM browser_entries WHERE token_hash=?1 AND agent IS NOT NULL AND expires_at>?2",
                        params![hash.as_slice(), now],
                        |r| r.get(0),
                    )
                    .optional()?;
                if exists.is_none() {
                    return Ok(Err(ApiError::entry_denied()));
                }
                true
            } else {
                false
            };
            let _ = has_entry;
            let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let attempts: i64 = tx.query_row(
                "UPDATE owner_login_limit SET
                    attempts=CASE WHEN window_start<=?1-60 THEN 1 WHEN attempts<31 THEN attempts+1 ELSE attempts END,
                    window_start=CASE WHEN window_start<=?1-60 THEN ?1 ELSE window_start END
                 WHERE singleton=1 RETURNING attempts",
                [now],
                |row| row.get(0),
            )?;
            // Count attempts even if the supplied client context cannot be used.
            tx.commit()?;
            if attempts > 30 {
                return Ok(Err(ApiError::limited()));
            }
            let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let verifier = tx
                .query_row(
                    "SELECT verifier,epoch FROM owner_access WHERE singleton=1 AND verifier IS NOT NULL",
                    [],
                    |row| Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, i64>(1)?)),
                )
                .optional()?;
            let epoch = verifier.and_then(|(expected, epoch)| {
                let matches = bool::from(expected.as_slice().ct_eq(&digest(&input.auth_key)));
                let valid = input.auth_key.strip_prefix("phuba1_").is_some_and(valid_generation);
                (matches && valid).then_some(epoch)
            });
            let Some(epoch) = epoch else {
                return Ok(Err(ApiError::unauthorized()));
            };
            let client = match ClientContext::resolve(input.client) {
                Ok(client) => client,
                Err(error) => return Ok(Err(error)),
            };
            if let Err(error) = client.register(&tx, input.sync_scope) {
                return Ok(Err(error));
            }
            let (entry_id, renewed_entry) = if let Some(hash) = entry_hash {
                let row: Option<(i64, i64)> = tx
                    .query_row(
                        "SELECT id, expires_at FROM browser_entries WHERE token_hash=?1 AND agent IS NOT NULL AND expires_at>?2",
                        params![hash.as_slice(), now],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?;
                let Some((id, expires_at)) = row else {
                    return Ok(Err(ApiError::entry_denied()));
                };
                let renewed = super::entry::maybe_renew_in_tx(&tx, id, &hash, expires_at, now)?;
                (Some(id), renewed)
            } else {
                (None, false)
            };
            let (Ok(secret), Ok(csrf)) = (random_hex(), random_hex()) else {
                return Ok(Err(ApiError::internal()));
            };
            let session = LoginSession {
                time_zone: dates::hub_zone(&tx)?,
                token: format!("phub2.{}.{secret}", client.id),
                csrf,
                client,
                sync_scope: input.sync_scope,
                renewed_entry,
            };
            let program = input.program;
            let expires = now + if program { PROGRAM_MAX_AGE } else { BROWSER_MAX_AGE };
            tx.execute(
                "INSERT INTO owner_sessions(token_hash,client_id,epoch,program,csrf,created_at,last_seen,expires_at,entry_id)
                 VALUES(?1,?2,?3,?4,?5,?6,?6,?7,?8)",
                params![digest(&session.token).as_slice(), session.client.id, epoch, program, session.csrf, now, expires, entry_id],
            )?;
            tx.commit()?;
            Ok(Ok(session))
        })
        .await
        .map_err(|_| ApiError::internal())?
}

pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/devices/me", get(device))
        .route(
            "/auth/login",
            post(login).layer(DefaultBodyLimit::max(1024)),
        )
        .route("/auth/session", get(session))
        .route("/auth/logout", post(logout))
        .route(
            "/settings/time-zone",
            post(set_time_zone).layer(DefaultBodyLimit::max(512)),
        )
        .route("/auth/client", post(client))
}

async fn login(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<LoginRequest>, JsonRejection>,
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
    let (entry_token, entry_hash) = if program {
        (None, None)
    } else {
        let Some(token) = super::entry::entry_cookie_value(&headers).map(str::to_owned) else {
            return Ok(super::entry::missing());
        };
        let hash = digest(&token);
        (Some(token), Some(hash))
    };
    let session = exchange_login(db, body, entry_hash).await?;
    let mut data = json!({"authenticated":true,"client":session.client,"csrf":session.csrf,"time_zone":session.time_zone.name()});
    if !session.sync_scope.is_all() {
        data["sync_scope"] = json!(session.sync_scope);
        data["module_sync_protocol"] = json!(sync::MODULE_PROTOCOL);
    }
    if program {
        data["session_token"] = json!(session.token);
        Ok(response(data, None))
    } else {
        let mut resp = response(data, Some(cookie(&session.token, false)));
        if session.renewed_entry
            && let Some(token) = entry_token
            && let Ok(header) = super::entry::set_cookie_header(&token).parse()
        {
            resp.headers_mut().append(SET_COOKIE, header);
        }
        Ok(resp)
    }
}

async fn session(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let credential = Credential::discovery(&headers)?;
    let browser = !credential.program;
    let digest = credential.digest;
    auth::authorized_read(db, credential, move |tx, device| {
        let csrf: String = tx.query_row(
            "SELECT csrf FROM owner_sessions WHERE token_hash=?1",
            [digest.as_slice()],
            |row| row.get(0),
        )?;
        let mut body = json!({"authenticated":true,"csrf":csrf,"device":device,"time_zone":dates::hub_zone(tx)?.name(),"sync_protocol":sync::PROTOCOL});
        if !device.sync_scope.is_all() {
            body["module_sync_protocol"] = json!(sync::MODULE_PROTOCOL);
        } else if browser {
            // Read progress in the same snapshot as the authenticated device.
            body["high_watermark"] = json!(sync::high_watermark(tx)?);
        }
        Ok(response(body, None))
    }).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TimeZoneSetting {
    time_zone: String,
}

async fn set_time_zone(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<TimeZoneSetting>, JsonRejection>,
) -> Result<Response, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    if credential.program {
        return Err(ApiError::bad_request("browser_session_required"));
    }
    auth::authorized(db, credential, move |tx, device| {
        device.sync_scope.check(Scope::All)?;
        let Json(input) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        let name = dates::zone(&input.time_zone)
            .map_err(ApiError::bad_request)?
            .name();
        if name != "UTC" && !name.contains('/') {
            return Err(ApiError::bad_request("unknown_time_zone"));
        }
        tx.execute(
            "UPDATE hub_settings SET time_zone=?1 WHERE singleton=1",
            [name],
        )?;
        Ok(response(json!({"time_zone":name}), None))
    })
    .await
}

async fn logout(State(db): State<Arc<Database>>, headers: HeaderMap) -> Result<Response, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    let digest = credential.digest;
    super::auth::authorized_without_entry_renewal(db, credential, move |tx, _| {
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
    let browser = !credential.program;
    auth::authorized_read(database, credential, move |tx, device| {
        let mut body = json!(device);
        // Only web pages consume the Hub preference during their normal refresh.
        // Program clients have a strict device-status response schema.
        if browser {
            body["time_zone"] = json!(dates::hub_zone(tx)?.name());
        }
        body["sync_protocol"] = json!(sync::PROTOCOL);
        if !device.sync_scope.is_all() {
            body["module_sync_protocol"] = json!(sync::MODULE_PROTOCOL);
        }
        Ok(Reply::ok(body))
    })
    .await
}

pub(super) fn same_origin(headers: &HeaderMap, program: bool) -> bool {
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
    if let Some(public) = config::origins().public.as_ref() {
        return Origins::host_matches(public, host)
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
        if clear { 0 } else { BROWSER_MAX_AGE },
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
