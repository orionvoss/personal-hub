//! Service-to-service ingress. No owner session, pull job or OAuth credential.
use super::{
    config::Config,
    effects,
    providers::{RemoteMessage, mime},
    rules, storage,
};
use crate::core::{
    http::{ApiError, Reply},
    storage::Database,
};
use axum::{
    extract::{Request, State},
    http::{StatusCode, header},
};
use rusqlite::{OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Arc;
use subtle::ConstantTimeEq;

const MAX_BYTES: usize = 25 * 1024 * 1024;
static ADMISSION: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    id: String,
    from: String,
    to: String,
    received_ms: i64,
    size: usize,
}

fn invalid() -> ApiError {
    ApiError::bad_request("invalid_mail_envelope")
}

impl Envelope {
    fn response(&self, status: &str) -> Reply {
        let mut reply = Reply::ok(json!({"id":self.id,"status":status}));
        if status == "rejected" {
            reply.status = StatusCode::UNPROCESSABLE_ENTITY;
        }
        reply
    }
    fn remote_id(&self) -> String {
        format!("cf:{}:{}", self.id, self.to)
    }

    fn route(&self, tx: &Transaction<'_>) -> Result<Option<String>, ApiError> {
        Ok(tx.query_row("SELECT account_id FROM mail_inbound_routes WHERE address=?1 AND enabled_since_ms<=?2",
            (&self.to,self.received_ms),|r|r.get(0)).optional()?)
    }

    // Source identities survive pruning, disabling, and address reuse. A changed
    // payload under the same key must never be acknowledged as a retry.
    fn duplicate(&self, tx: &Transaction<'_>, digest: &str) -> Result<bool, ApiError> {
        let deleted = tx
            .query_row(
                "SELECT mime_hash,envelope_hash FROM mail_deleted_deliveries WHERE source_hash=?1",
                [storage::hash_bytes(self.remote_id().as_bytes())],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?;
        if let Some((mime, envelope)) = deleted {
            if mime != digest || envelope != storage::hash_bytes(json!(self).to_string().as_bytes())
            {
                return Err(ApiError::conflict("mail_delivery_mismatch"));
            }
            return Ok(true);
        }
        let saved=tx.query_row("SELECT json_extract(m.data,'$.mime.hash'),json_extract(m.data,'$.raw.hash')
            FROM mail_remote_ids r JOIN mail_objects m ON m.id=r.object_id JOIN mail_objects a ON a.id=r.account_id
            WHERE r.kind='message' AND r.remote_id=?1 AND json_extract(a.data,'$.provider')='cloudflare'",
            [self.remote_id()],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).optional()?;
        let Some((hash, raw)) = saved else {
            return Ok(false);
        };
        let metadata: serde_json::Value =
            serde_json::from_slice(&storage::blob(tx, &raw)?).map_err(|_| ApiError::internal())?;
        if hash != digest || metadata["message"] != json!(self) {
            return Err(ApiError::conflict("mail_delivery_mismatch"));
        }
        Ok(true)
    }
}

pub(super) async fn deliver(
    State(db): State<Arc<Database>>,
    req: Request,
) -> Result<Reply, ApiError> {
    let config = Config::load()
        .map_err(|_| ApiError::internal())?
        .inbound
        .ok_or_else(ApiError::entry_denied)?;
    let headers = req.headers();
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or_else(ApiError::unauthorized)?;
    if !bool::from(config.token.as_bytes().ct_eq(token.as_bytes())) {
        return Err(ApiError::unauthorized());
    }
    if headers
        .get(header::CONTENT_TYPE)
        .is_none_or(|v| v != "message/rfc822")
    {
        return Err(invalid());
    }
    let encoded = headers.get("x-mail-envelope").ok_or_else(invalid)?;
    let mut env: Envelope = serde_json::from_slice(
        &percent_encoding::percent_decode(encoded.as_bytes()).collect::<Vec<_>>(),
    )
    .map_err(|_| invalid())?;
    if env.size > MAX_BYTES {
        return Err(ApiError::payload_too_large());
    }
    if env.size == 0
        || env.id.len() != 32
        || !env
            .id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        || !rules::line(&env.from, 320)
        || !rules::line(&env.to, 320)
        || env.received_ms <= 0
        || env.received_ms > (super::oauth::now() + 300) * 1000
    {
        return Err(invalid());
    }
    env.to.make_ascii_lowercase();
    if !rules::valid_address(&env.to) {
        return Ok(env.response("rejected"));
    }
    let _permit = ADMISSION
        .try_acquire()
        .map_err(|_| ApiError::service_unavailable("mail_inbound_busy"))?;
    let bytes = axum::body::to_bytes(req.into_body(), MAX_BYTES)
        .await
        .map_err(|_| ApiError::payload_too_large())?;
    if bytes.len() != env.size {
        return Err(invalid());
    }
    let (env, known, route) = storage::internal(db.clone(), move |tx| {
        let known = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM mail_remote_ids r JOIN mail_objects a ON a.id=r.account_id
             WHERE r.kind='message' AND r.remote_id=?1 AND json_extract(a.data,'$.provider')='cloudflare')
             OR EXISTS(SELECT 1 FROM mail_deleted_deliveries WHERE source_hash=?2)",
            (env.remote_id(),storage::hash_bytes(env.remote_id().as_bytes())),
            |r| r.get::<_, bool>(0),
        )?;
        let route = if config.allows(&env.to) {env.route(tx)?} else {None};
        Ok((env, known, route))
    })
    .await?;
    if !known && route.is_none() {
        return Ok(env.response("rejected"));
    }
    let (remote, digest) = tokio::task::spawn_blocking(move || {
        let digest = storage::hash_bytes(&bytes);
        let mut remote = RemoteMessage::default();
        if !known {
            match mime::hydrate(&bytes, &mut remote) {
                Ok(true) => remote.content_error = Some("mail_invalid_mime"),
                Ok(false) => {}
                Err(e) => {
                    // Preserve the exact bytes even when the parser cannot produce a view.
                    remote.mime = Some(bytes.to_vec());
                    remote.content_error = Some(e.code);
                }
            }
        }
        (remote, digest)
    })
    .await
    .map_err(|_| ApiError::internal())?;
    storage::internal(db, move |tx| {
        if env.duplicate(tx, &digest)? {
            return Ok(env.response("duplicate"));
        }
        let Some(account) = env.route(tx)? else {
            return Ok(env.response("rejected"));
        };
        if route.as_ref() != Some(&account) || known {
            return Ok(env.response("rejected"));
        }
        let mut remote = remote;
        remote.raw = json!(env);
        remote.id = env.remote_id();
        remote.folder_id = "INBOX".into();
        remote.received_at = Some(
            chrono::DateTime::from_timestamp_millis(env.received_ms)
                .ok_or_else(invalid)?
                .to_rfc3339(),
        );
        tx.execute(
            "INSERT INTO receipt_namespaces(id) VALUES('mail-inbound') ON CONFLICT DO NOTHING",
            [],
        )?;
        let saved = effects::store_message(tx, "mail-inbound".into(), account, remote)?;
        let complete = matches!(saved.data,Some(super::Data::Message(d)) if d.content_complete);
        Ok(env.response(if complete {
            "stored"
        } else {
            "stored_incomplete"
        }))
    })
    .await
}
