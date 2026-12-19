//! Browser admission is independent of owner credentials and sync identities.
use super::{Credential, digest, now, random_hex};
use crate::core::{
    http::{ApiError, asset, page_asset},
    storage::Database,
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{HeaderMap, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Redirect, Response},
    routing::get,
};
use rusqlite::{OptionalExtension, params};
use std::{ffi::OsString, net::SocketAddr, sync::Arc};

const AGE: i64 = 180 * 86400;
const COOKIE: &str = "__Host-phub_entry";

pub(crate) async fn admin(
    db: &Database,
    args: Vec<OsString>,
    bind: SocketAddr,
) -> Result<(), String> {
    let args: Vec<_> = args.iter().map(|v| v.to_str().unwrap_or("")).collect();
    match args.as_slice() {
        ["entry", "invite"] => {
            let origin = std::env::var("PERSONAL_HUB_PUBLIC_ORIGIN")
                .unwrap_or_else(|_| format!("http://{bind}"));
            let secret = random_hex()?;
            let hash = digest(&secret);
            db.call("issue invitation", move |c| {
                let t = now();
                c.execute("DELETE FROM browser_entries WHERE expires_at<=?1",[t])?;
                c.execute(
                    "INSERT INTO browser_entries(token_hash,created_at,expires_at) VALUES(?1,?2,?3)",
                    params![hash,t,t+600]
                )
            }).await?;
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

pub(super) fn cookie_hash(h: &HeaderMap) -> Option<[u8; 32]> {
    let mut values = h
        .get_all("cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|s| s.split(';'))
        .filter_map(|v| v.trim().split_once('='))
        .filter(|(name, _)| *name == COOKIE);
    let (_, v) = values.next()?;
    (values.next().is_none() && v.len() == 64).then(|| digest(v))
}

pub(super) async fn lookup(db: &Database, h: &HeaderMap) -> Result<Option<i64>, ApiError> {
    let Some(hash) = cookie_hash(h) else {
        return Ok(None);
    };
    db.call("check entry", move |c| {
        c.query_row(
            "SELECT id FROM browser_entries WHERE token_hash=?1 AND agent IS NOT NULL AND expires_at>?2",
            params![hash,now()], |r| r.get(0)
        ).optional()
    }).await.map_err(|_|ApiError::internal())
}

pub(super) fn missing() -> Response {
    (
        StatusCode::NOT_FOUND,
        [("cache-control", "no-store"), ("x-entry-state", "denied")],
        "Not Found",
    )
        .into_response()
}

async fn redeem(
    State(db): State<Arc<Database>>,
    h: HeaderMap,
    body: Result<Json<String>, axum::extract::rejection::JsonRejection>,
) -> Result<Response, ApiError> {
    let Ok(Json(secret)) = body else {
        return Ok(missing());
    };
    if !super::http::same_origin(&h, false) || secret.len() != 64 {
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
            (
                "set-cookie",
                format!("{COOKIE}={token}; Path=/; Secure; HttpOnly; SameSite=Lax; Max-Age={AGE}"),
            ),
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
            get(|| async { asset("text/javascript", include_str!("../../../web/invite.js")) }),
        )
        .route(
            "/login",
            get(|| async { page_asset("", include_str!("../../../web/login.html")) }),
        )
        .route(
            "/login.js",
            get(|| async { asset("text/javascript", include_str!("../../../web/login.js")) }),
        )
        .route(
            "/login.css",
            get(|| async { asset("text/css", include_str!("../../../web/login.css")) }),
        )
}

async fn invitation() -> impl IntoResponse {
    let page = page_asset(
        "",
        r#"<!doctype html><title>404</title>Not Found<script src="/invite.js"></script>"#,
    );
    (StatusCode::NOT_FOUND, page)
}

pub(crate) async fn gate(
    State(db): State<Arc<Database>>,
    req: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let path = req.uri().path();
    let h = req.headers();
    let agent = path.starts_with("/probe/agent/");
    if path == "/health" {
        if crate::modules::probe::http::agent_origin()
            .is_some_and(|o| h.get("host").is_some_and(|host| host == &o[8..]))
        {
            return Ok(missing());
        }
        return Ok(next.run(req).await);
    }
    if let Ok(public) = std::env::var("PERSONAL_HUB_PUBLIC_ORIGIN") {
        let origin = if agent {
            crate::modules::probe::http::agent_origin()
        } else {
            Some(public)
        };
        if !origin.is_some_and(|o| h.get("host").is_some_and(|host| host == &o[8..])) {
            return Ok(missing());
        }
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
        "/" | "/calendar" | "/finance" | "/materials" | "/mail" | "/vault" | "/probe"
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
        ) && h.contains_key("cookie")
            && !h.contains_key("authorization")
            && lookup(&db, h).await?.is_none()
        {
            return Ok(missing());
        }
        return Ok(next.run(req).await);
    }
    if lookup(&db, h).await?.is_none() {
        return Ok(missing());
    }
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
            | "/assets/shared/vault-handoff.js"
    ) {
        return Ok(next.run(req).await);
    }
    let logged = match Credential::discovery(h) {
        Ok(c) if !c.program => db
            .call("check browser session", move |conn| {
                Ok(c.authenticate(&conn.transaction()?).is_ok())
            })
            .await
            .map_err(|_| ApiError::internal())?,
        _ => false,
    };
    if path == "/login" {
        return Ok(if logged {
            Redirect::to("/").into_response()
        } else {
            next.run(req).await
        });
    }
    if !logged {
        if page && req.method() == Method::GET {
            let mut r = Redirect::to(&format!("/login?next={path}")).into_response();
            r.headers_mut()
                .insert("cache-control", "no-store".parse().unwrap());
            return Ok(r);
        }
        return Ok(missing());
    }
    let mut response = next.run(req).await;
    if page {
        response
            .headers_mut()
            .insert("x-entry-state", "active".parse().unwrap());
    }
    Ok(response)
}
