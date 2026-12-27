//! Browser admission is independent of owner credentials and sync identities.
use super::{Credential, auth::ShellState, digest, now, random_hex};
use crate::core::{
    config::{self, Origins},
    http::{ApiError, cached_asset, etag_for, page_asset},
    storage::Database,
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{
        HeaderMap, Method, StatusCode,
        header::{COOKIE as COOKIE_HEADER, HOST, SET_COOKIE},
    },
    middleware::Next,
    response::{IntoResponse, Redirect, Response},
    routing::get,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rusqlite::{OptionalExtension, Transaction, params};
use std::{
    cell::RefCell,
    ffi::OsString,
    net::SocketAddr,
    sync::{Arc, LazyLock},
};

pub(super) const AGE: i64 = 180 * 86400;
pub(super) const RENEW_WINDOW: i64 = 90 * 86400;
const INVITE_TTL: i64 = 600;
const INVITE_SECRET_BYTES: usize = 16;
const INVITE_SECRET_LEN: usize = 22;
const COOKIE: &str = "__Host-phub_entry";

static INVITE_JS_ETAG: LazyLock<String> =
    LazyLock::new(|| etag_for(include_str!("../../../web/invite.js")));
static LOGIN_JS_ETAG: LazyLock<String> =
    LazyLock::new(|| etag_for(include_str!("../../../web/login.js")));
static LOGIN_CSS_ETAG: LazyLock<String> =
    LazyLock::new(|| etag_for(include_str!("../../../web/login.css")));

#[derive(Default)]
struct EntrySlot {
    verified: bool,
    renewed: bool,
}

tokio::task_local! {
    static REQUEST_ENTRY: RefCell<EntrySlot>;
}

pub(super) fn note_verified(renewed: bool) {
    let _ = REQUEST_ENTRY.try_with(|slot| {
        let mut slot = slot.borrow_mut();
        slot.verified = true;
        slot.renewed |= renewed;
    });
}

fn random_invite_secret() -> Result<String, String> {
    let mut bytes = [0u8; INVITE_SECRET_BYTES];
    getrandom::fill(&mut bytes).map_err(|_| "secure_random_unavailable".to_owned())?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn valid_invite_secret(secret: &str) -> bool {
    if secret.len() != INVITE_SECRET_LEN {
        return false;
    }
    let Ok(bytes) = URL_SAFE_NO_PAD.decode(secret) else {
        return false;
    };
    bytes.len() == INVITE_SECRET_BYTES && URL_SAFE_NO_PAD.encode(&bytes) == secret
}

pub(super) fn set_cookie_header(token: &str) -> String {
    format!("{COOKIE}={token}; Path=/; Secure; HttpOnly; SameSite=Lax; Max-Age={AGE}")
}

pub(super) fn maybe_renew_in_tx(
    tx: &Transaction<'_>,
    entry_id: i64,
    entry_hash: &[u8; 32],
    expires_at: i64,
    current: i64,
) -> rusqlite::Result<bool> {
    let renew_before = current.saturating_add(RENEW_WINDOW);
    if expires_at >= renew_before {
        return Ok(false);
    }
    let changed = tx.execute(
        "UPDATE browser_entries SET expires_at=?1
         WHERE id=?2 AND token_hash=?3 AND agent IS NOT NULL AND expires_at>?4 AND expires_at<?5",
        params![
            current.saturating_add(AGE),
            entry_id,
            entry_hash.as_slice(),
            current,
            renew_before
        ],
    )?;
    Ok(changed == 1)
}

pub(crate) async fn admin(
    db: &Database,
    args: Vec<OsString>,
    bind: SocketAddr,
) -> Result<(), String> {
    let args: Vec<_> = args.iter().map(|v| v.to_str().unwrap_or("")).collect();
    match args.as_slice() {
        ["entry", "invite"] => {
            let origin = config::origins()
                .public
                .as_ref()
                .map(|o| o.as_str().to_owned())
                .unwrap_or_else(|| format!("http://{bind}"));
            let secret = random_invite_secret()?;
            let hash = digest(&secret);
            db.call("issue invitation", move |c| {
                let t = now();
                c.execute("DELETE FROM browser_entries WHERE expires_at<=?1", [t])?;
                c.execute(
                    "INSERT INTO browser_entries(token_hash,created_at,expires_at) VALUES(?1,?2,?3)",
                    params![hash, t, t + INVITE_TTL],
                )
            })
            .await?;
            println!("{origin}/invite#{secret}");
        }
        ["entry", "list"] => {
            let rows = db.call("list entries", |c| {
                let mut q = c.prepare(
                    "SELECT id,datetime(created_at,'unixepoch'),datetime(expires_at,'unixepoch'),agent
                     FROM browser_entries WHERE expires_at>?1 ORDER BY id"
                )?;
                q.query_map([now()], |r| {
                    let agent = r.get::<_, Option<String>>(3)?;
                    Ok(format!("{}  {}  {}  {}", r.get::<_, i64>(0)?, r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?, agent.as_deref().unwrap_or("[invite]")))
                })?.collect::<Result<Vec<_>, _>>()
            }).await?;
            println!("ID  Created (UTC)        Expires (UTC)        Browser");
            for row in rows {
                println!("{row}");
            }
        }
        ["entry", "revoke", id] => {
            let id = id.parse::<i64>().map_err(|_| "invalid entry ID")?;
            if db
                .call("revoke entry", move |c| {
                    c.execute("DELETE FROM browser_entries WHERE id=?1", [id])
                })
                .await?
                == 0
            {
                return Err("entry not found".into());
            }
        }
        ["entry", "revoke-all"] => {
            db.call("revoke entries", |c| {
                c.execute("DELETE FROM browser_entries", [])
            })
            .await?;
        }
        _ => return Err("usage: entry invite|list|revoke ID|revoke-all".into()),
    }
    Ok(())
}

pub(super) fn entry_cookie_value(h: &HeaderMap) -> Option<&str> {
    let mut values = h
        .get_all(COOKIE_HEADER)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|s| s.split(';'))
        .filter_map(|v| v.trim().split_once('='))
        .filter(|(name, _)| *name == COOKIE);
    let (_, v) = values.next()?;
    let valid = values.next().is_none()
        && v.len() == 64
        && v.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    valid.then_some(v)
}

pub(super) fn cookie_hash(h: &HeaderMap) -> Option<[u8; 32]> {
    entry_cookie_value(h).map(digest)
}

pub(super) async fn lookup_hash(db: &Database, hash: [u8; 32]) -> Result<Option<i64>, ApiError> {
    db.call("check entry", move |c| {
        c.query_row(
            "SELECT id FROM browser_entries WHERE token_hash=?1 AND agent IS NOT NULL AND expires_at>?2",
            params![hash, now()],
            |r| r.get(0),
        )
        .optional()
    })
    .await
    .map_err(|_| ApiError::internal())
}

pub(super) fn missing() -> Response {
    ApiError::entry_denied().into_response()
}

fn is_entry_denied(response: &Response) -> bool {
    response.status() == StatusCode::NOT_FOUND
        && response
            .headers()
            .get("x-entry-state")
            .is_some_and(|v| v == "denied")
}

async fn redeem(
    State(db): State<Arc<Database>>,
    h: HeaderMap,
    body: Result<Json<String>, axum::extract::rejection::JsonRejection>,
) -> Result<Response, ApiError> {
    let Ok(Json(secret)) = body else {
        return Ok(missing());
    };
    if !super::http::same_origin(&h, false) || !valid_invite_secret(&secret) {
        return Ok(missing());
    }
    let agent: String = h
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("unknown")
        .chars()
        .filter(|c| !c.is_control())
        .take(180)
        .collect();
    let token = random_hex().map_err(|_| ApiError::internal())?;
    let hash = digest(&token);
    // Conditional rotation is one SQLite write, including under concurrent POSTs.
    let changed = db
        .call("redeem invitation", move |c| {
            let t = now();
            c.execute(
                "UPDATE browser_entries SET token_hash=?1,created_at=?2,expires_at=?3,agent=?4
             WHERE token_hash=?5 AND agent IS NULL AND expires_at>?2",
                params![hash, t, t + AGE, agent, digest(&secret)],
            )
        })
        .await
        .map_err(|_| ApiError::internal())?;
    if changed != 1 {
        return Ok(missing());
    }
    Ok((
        StatusCode::NO_CONTENT,
        [
            ("cache-control", "no-store".to_owned()),
            ("set-cookie", set_cookie_header(&token)),
        ],
    )
        .into_response())
}

pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route(
            "/invite",
            get(invitation)
                .post(redeem)
                .layer(DefaultBodyLimit::max(128)),
        )
        .route(
            "/invite.js",
            get(|h: HeaderMap| async move {
                cached_asset(
                    &h,
                    "text/javascript; charset=utf-8",
                    include_str!("../../../web/invite.js"),
                    &INVITE_JS_ETAG,
                )
            }),
        )
        .route(
            "/login",
            get(|| async { page_asset("", include_str!("../../../web/login.html")) }),
        )
        .route(
            "/login.js",
            get(|h: HeaderMap| async move {
                cached_asset(
                    &h,
                    "text/javascript; charset=utf-8",
                    include_str!("../../../web/login.js"),
                    &LOGIN_JS_ETAG,
                )
            }),
        )
        .route(
            "/login.css",
            get(|h: HeaderMap| async move {
                cached_asset(
                    &h,
                    "text/css; charset=utf-8",
                    include_str!("../../../web/login.css"),
                    &LOGIN_CSS_ETAG,
                )
            }),
        )
}

async fn invitation() -> impl IntoResponse {
    let page = page_asset(
        "",
        r#"<!doctype html><title>404</title>Not Found<script src="/invite.js"></script>"#,
    );
    (StatusCode::NOT_FOUND, page)
}

fn host_matches(expected: &config::ParsedOrigin, headers: &HeaderMap) -> bool {
    let mut hosts = headers.get_all(HOST).iter();
    let Some(host) = hosts.next().and_then(|v| v.to_str().ok()) else {
        return false;
    };
    hosts.next().is_none() && Origins::host_matches(expected, host)
}

fn append_renewed_cookie(response: &mut Response, token: &str) {
    if let Ok(value) = set_cookie_header(token).parse() {
        response.headers_mut().append(SET_COOKIE, value);
    }
}

pub(crate) async fn gate(
    State(db): State<Arc<Database>>,
    req: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let path = req.uri().path();
    let h = req.headers();
    let agent = path.starts_with("/probe/agent/");
    let origins = config::origins();
    if path == "/health" {
        if origins.agent.as_ref().is_some_and(|o| host_matches(o, h)) {
            return Ok(missing());
        }
        return Ok(next.run(req).await);
    }
    if let Some(public) = origins.public.as_ref() {
        let expected = if agent {
            origins.agent.as_ref()
        } else {
            Some(public)
        };
        if !expected.is_some_and(|o| host_matches(o, h)) {
            return Ok(missing());
        }
    }
    // Preserve public Host checks. Delivery authenticates independently of browser sessions.
    if path == "/mail/inbound/cloudflare" && req.method() == Method::POST {
        return Ok(next.run(req).await);
    }
    if agent {
        return Ok(
            if matches!(
                (req.method(), path),
                (
                    &Method::POST,
                    "/probe/agent/register" | "/probe/agent/report"
                ) | (&Method::GET, "/probe/agent/tasks")
            ) {
                next.run(req).await
            } else {
                missing()
            },
        );
    }
    let page = matches!(
        path,
        "/" | "/calendar" | "/finance" | "/materials" | "/mail" | "/probe"
    );
    let shell = page
        || path.starts_with("/assets/")
        || matches!(
            path,
            "/service-worker.js" | "/login" | "/login.js" | "/login.css"
        );
    if !shell {
        // Program logins and Bearer APIs keep their own authentication. OAuth validates stored state.
        if !matches!(
            path,
            "/invite" | "/invite.js" | "/mail/oauth/callback" | "/auth/login"
        ) && h.contains_key(COOKIE_HEADER)
            && !h.contains_key("authorization")
        {
            let Some(entry_token) = entry_cookie_value(h).map(str::to_owned) else {
                return Ok(missing());
            };
            let entry_hash = digest(&entry_token);
            if super::auth::has_browser_session_cookie(h) {
                let (mut response, slot) = REQUEST_ENTRY
                    .scope(RefCell::new(EntrySlot::default()), async {
                        let response = next.run(req).await;
                        let slot = REQUEST_ENTRY.with(|cell| {
                            let s = cell.borrow();
                            (s.verified, s.renewed)
                        });
                        (response, slot)
                    })
                    .await;
                if slot.0 {
                    if slot.1 {
                        append_renewed_cookie(&mut response, &entry_token);
                    }
                    return Ok(response);
                }
                if is_entry_denied(&response) {
                    return Ok(response);
                }
                if lookup_hash(&db, entry_hash).await?.is_none() {
                    return Ok(missing());
                }
                return Ok(response);
            }
            if lookup_hash(&db, entry_hash).await?.is_none() {
                return Ok(missing());
            }
        }
        return Ok(next.run(req).await);
    }
    let Some(entry_token) = entry_cookie_value(h).map(str::to_owned) else {
        return Ok(missing());
    };
    let entry_hash = digest(&entry_token);
    if matches!(
        path,
        "/login.js"
            | "/login.css"
            | "/assets/shared/access.js"
            | "/assets/shared/hub-key.js"
            | "/assets/shared/preferences.js"
            | "/assets/shared/dom.js"
            | "/assets/shared/requests.js"
            | "/assets/shared/offline.js"
    ) {
        if lookup_hash(&db, entry_hash).await?.is_none() {
            return Ok(missing());
        }
        return Ok(next.run(req).await);
    }
    let credential = Credential::discovery(h).ok().filter(|c| !c.program);
    let state = db
        .call("check browser shell", move |conn| {
            super::auth::check_browser_shell(conn, entry_hash, credential)
        })
        .await
        .map_err(|_| ApiError::internal())?;
    let renewed_entry = match state {
        ShellState::Denied => return Ok(missing()),
        ShellState::EntryOnly => {
            if path == "/login" {
                return Ok(next.run(req).await);
            }
            if page && req.method() == Method::GET {
                let mut r = Redirect::to(&format!("/login?next={path}")).into_response();
                r.headers_mut()
                    .insert("cache-control", "no-store".parse().unwrap());
                return Ok(r);
            }
            return Ok(missing());
        }
        ShellState::LoggedIn { renewed_entry } => renewed_entry,
    };
    let is_login = path == "/login";
    let mut response = if is_login {
        Redirect::to("/").into_response()
    } else {
        next.run(req).await
    };
    if page && !is_login {
        response
            .headers_mut()
            .insert("x-entry-state", "active".parse().unwrap());
    }
    if renewed_entry {
        append_renewed_cookie(&mut response, &entry_token);
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invite_secret_uses_22_char_canonical_base64url() {
        let secret = random_invite_secret().unwrap();
        assert_eq!(secret.len(), 22);
        assert!(valid_invite_secret(&secret));
        assert!(!valid_invite_secret(&"a".repeat(64)));
        assert!(!valid_invite_secret(&format!("{secret}==")));
        assert!(!valid_invite_secret(&"A".repeat(21)));
        // Non-canonical trailing bits in 22nd Base64URL char must be rejected.
        let mut chars: Vec<char> = secret.chars().collect();
        chars[21] = 'B';
        let non_canonical: String = chars.into_iter().collect();
        assert!(!valid_invite_secret(&non_canonical));
    }
}
