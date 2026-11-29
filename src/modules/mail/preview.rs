//! Browser-bound preview tickets and a sandboxed document response.
mod sanitize;

use super::{Attachment, Data, MessageData, effects, storage};
use crate::core::{
    http::{ApiError, Reply},
    identity::{self, BrowserBinding, Credential, Scope},
    storage::Database,
    sync,
};
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State, rejection::JsonRejection},
    http::{HeaderMap, HeaderValue, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

const TICKET_LIFETIME: Duration = Duration::from_secs(60);
const MAX_TICKETS: usize = 128;
const MAX_PREVIEW_HTML: usize = 4 * 1024 * 1024;

struct Ticket {
    browser: BrowserBinding,
    generation: String,
    message: String,
    version: i64,
    external_images: bool,
    expires: Instant,
}

struct Previews {
    tickets: Mutex<HashMap<String, Ticket>>,
    rendering: Arc<Semaphore>,
}

impl Previews {
    fn new() -> Self {
        Self {
            tickets: Mutex::default(),
            rendering: Arc::new(Semaphore::new(2)),
        }
    }

    fn save(&self, key: String, ticket: Ticket) -> Result<(), ApiError> {
        let mut tickets = self.tickets.lock().map_err(|_| ApiError::internal())?;
        let now = Instant::now();
        tickets.retain(|_, old| old.expires > now);
        if tickets.len() >= MAX_TICKETS
            && let Some(oldest) = tickets
                .iter()
                .min_by_key(|(_, t)| t.expires)
                .map(|(k, _)| k.clone())
        {
            tickets.remove(&oldest);
        }
        tickets.insert(key, ticket);
        Ok(())
    }

    fn redeem(&self, key: &str, headers: &HeaderMap) -> Result<(Credential, Ticket), ApiError> {
        let mut tickets = self.tickets.lock().map_err(|_| ApiError::internal())?;
        let ticket = tickets
            .get(key)
            .filter(|ticket| ticket.expires > Instant::now())
            .ok_or_else(ApiError::unauthorized)?;
        let credential = ticket.browser.credential(headers)?;
        let ticket = tickets.remove(key).ok_or_else(ApiError::unauthorized)?;
        Ok((credential, ticket))
    }
}

pub(super) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/mail/messages/{id}/preview-ticket", post(issue))
        .route("/mail/preview", get(render))
        .layer(Extension(Arc::new(Previews::new())))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PreviewRequest {
    version: i64,
    external_images: bool,
}

fn message(conn: &Connection, id: &str, version: i64) -> Result<Box<MessageData>, ApiError> {
    let value = storage::load(conn, id)?
        .filter(|value| !value.deleted)
        .ok_or_else(|| ApiError::not_found("mail_object_not_found"))?;
    if value.version != version {
        return Err(ApiError::conflict("mail_source_changed"));
    }
    match value.data {
        Some(Data::Message(message)) if message.body.is_some() => Ok(message),
        _ => Err(ApiError::not_found("mail_preview_unavailable")),
    }
}

async fn issue(
    State(db): State<Arc<Database>>,
    Extension(previews): Extension<Arc<Previews>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Result<Json<PreviewRequest>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    let browser = credential.browser_binding()?;
    let Json(request) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
    if !identity::valid_id(&id) || request.version < 1 {
        return Err(ApiError::bad_request("invalid_mail_id"));
    }
    let ticket = identity::authorized_read(db, credential, move |conn, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Mail)?;
        if device.baseline_required {
            return Err(ApiError::conflict("baseline_required"));
        }
        message(conn, &id, request.version)?;
        Ok(Ticket {
            browser,
            generation: device.sync_generation,
            message: id,
            version: request.version,
            external_images: request.external_images,
            expires: Instant::now() + TICKET_LIFETIME,
        })
    })
    .await?;
    let key = effects::random_id()?;
    previews.save(key.clone(), ticket)?;
    Ok(Reply::ok(json!({"ticket":key})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PreviewQuery {
    ticket: String,
}

#[derive(Deserialize)]
struct Body {
    html: String,
}

struct Source {
    html: String,
    mime: Option<Vec<u8>>,
    attachments: Vec<Attachment>,
}

impl Source {
    fn from_message(conn: &Connection, message: MessageData) -> Result<Self, ApiError> {
        let reference = message.body.ok_or_else(ApiError::internal)?;
        let body: Body = serde_json::from_slice(&storage::blob(conn, &reference.hash)?)
            .map_err(|_| ApiError::internal())?;
        if body.html.is_empty() || body.html.len() > MAX_PREVIEW_HTML {
            return Err(ApiError::not_found("mail_preview_unavailable"));
        }
        let attachments: Vec<_> = message
            .attachments
            .into_iter()
            .filter(sanitize::eligible_bitmap)
            .collect();
        let mime = if !attachments.is_empty() {
            message
                .mime
                .map(|source| storage::blob(conn, &source.hash))
                .transpose()?
        } else {
            None
        };
        Ok(Self {
            html: body.html,
            mime,
            attachments,
        })
    }
}

async fn render(
    State(db): State<Arc<Database>>,
    Extension(previews): Extension<Arc<Previews>>,
    headers: HeaderMap,
    Query(query): Query<PreviewQuery>,
) -> Result<Response, ApiError> {
    if headers
        .get("sec-fetch-site")
        .is_none_or(|v| v != "same-origin")
        || headers.get("sec-fetch-dest").is_none_or(|v| v != "iframe")
        || headers
            .get("sec-fetch-mode")
            .is_none_or(|v| v != "navigate")
        || !sync::valid_generation(&query.ticket)
    {
        return Err(ApiError::unauthorized());
    }
    let permit = previews
        .rendering
        .clone()
        .try_acquire_owned()
        .map_err(|_| ApiError::conflict("mail_preview_busy"))?;
    let (credential, ticket) = previews.redeem(&query.ticket, &headers)?;
    let external_images = ticket.external_images;
    let source = identity::authorized_read(db, credential, move |conn, device| {
        device.sync_scope.check(Scope::Mail)?;
        if device.sync_generation != ticket.generation || device.baseline_required {
            return Err(ApiError::unauthorized());
        }
        let message = message(conn, &ticket.message, ticket.version)?;
        Source::from_message(conn, *message)
    })
    .await?;
    let document = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        sanitize::document(source, external_images)
    })
    .await
    .map_err(|_| ApiError::internal())?;
    let image_policy = if external_images {
        "data: https:"
    } else {
        "data:"
    };
    let csp = format!(
        "sandbox allow-popups allow-popups-to-escape-sandbox; default-src 'none'; \
         base-uri 'none'; form-action 'none'; frame-ancestors 'self'; \
         style-src 'unsafe-inline'; img-src {image_policy}"
    );
    Ok((
        [
            (
                header::CONTENT_SECURITY_POLICY,
                HeaderValue::from_str(&csp).map_err(|_| ApiError::internal())?,
            ),
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/html; charset=utf-8"),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            (
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            ),
            (
                header::X_FRAME_OPTIONS,
                HeaderValue::from_static("SAMEORIGIN"),
            ),
            (
                header::REFERRER_POLICY,
                HeaderValue::from_static("no-referrer"),
            ),
        ],
        document,
    )
        .into_response())
}
