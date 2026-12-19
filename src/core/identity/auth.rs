//! Request credential extraction, session/context verification, and write-locked transactions.
use super::{Device, Scope, valid_id};
use crate::core::{http::ApiError, storage::Database, sync::valid_generation};
use axum::http::{
    HeaderMap,
    header::{AUTHORIZATION, COOKIE},
};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use subtle::ConstantTimeEq;

const LAST_SEEN_REFRESH_SECONDS: i64 = 300;

// Neither Debug nor Serialize: credentials must never appear in diagnostics.
pub(crate) struct Credential {
    pub(super) device_id: String,
    pub(super) digest: [u8; 32],
    pub(super) program: bool,
    entry: Option<[u8; 32]>,
    pub(super) csrf: Option<String>,
    pub(super) discovery: bool,
    pub(super) context: Option<(String, [u8; 32])>,
}

// Retained behind a short-lived capability after authenticating a browser POST.
pub(crate) struct BrowserBinding {
    digest: [u8; 32],
    context: (String, [u8; 32]),
}

impl BrowserBinding {
    pub(crate) fn credential(&self, headers: &HeaderMap) -> Result<Credential, ApiError> {
        let mut credential = Credential::discovery(headers)?;
        if credential.program
            || credential.context.is_some()
            || !bool::from(credential.digest.ct_eq(&self.digest))
        {
            return Err(ApiError::unauthorized());
        }
        credential.context = Some(self.context.clone());
        Ok(credential)
    }
}

pub(super) fn digest(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

pub(super) fn proof_digest(id: &str, secret: &str) -> Option<[u8; 32]> {
    (valid_id(id) && valid_generation(secret))
        .then(|| digest(&format!("client-v1\0{id}\0{secret}")))
}

pub(super) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

pub(super) fn browser_cookie_name() -> &'static str {
    if std::env::var_os("PERSONAL_HUB_PUBLIC_ORIGIN").is_some() {
        "__Host-phub_session"
    } else {
        "phub_session"
    }
}

impl Credential {
    pub(crate) fn browser_binding(&self) -> Result<BrowserBinding, ApiError> {
        if self.program || self.discovery {
            return Err(ApiError::unauthorized());
        }
        Ok(BrowserBinding {
            digest: self.digest,
            context: self.context.clone().ok_or_else(ApiError::unauthorized)?,
        })
    }

    /// Bound only after `authorized` accepts the Cookie or Bearer request.
    /// OAuth state stores this one-way identity, never the raw session secret.
    pub(crate) fn oauth_session_binding(&self) -> [u8; 32] {
        self.digest
    }

    pub(crate) fn from_headers(headers: &HeaderMap) -> Result<Self, ApiError> {
        Self::parse(headers, false)
    }

    pub(crate) fn discovery(headers: &HeaderMap) -> Result<Self, ApiError> {
        Self::parse(headers, true)
    }

    fn parse(headers: &HeaderMap, discovery: bool) -> Result<Self, ApiError> {
        let authorizations: Vec<_> = headers.get_all(AUTHORIZATION).iter().collect();
        let cookie_name = browser_cookie_name();
        let cookies: Vec<_> = headers
            .get_all(COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(';'))
            .filter_map(|v| v.trim().split_once('='))
            .filter(|(name, _)| *name == cookie_name)
            .map(|(_, value)| value)
            .collect();
        let (program, token) = match (authorizations.as_slice(), cookies.as_slice()) {
            ([value], []) => {
                let (scheme, token) = value
                    .to_str()
                    .map_err(|_| ApiError::unauthorized())?
                    .split_once(' ')
                    .ok_or_else(ApiError::unauthorized)?;
                if !scheme.eq_ignore_ascii_case("Bearer") {
                    return Err(ApiError::unauthorized());
                }
                (true, token)
            }
            ([], [value]) => (false, *value),
            _ => return Err(ApiError::unauthorized()),
        };
        if headers
            .get("sec-fetch-site")
            .is_some_and(|v| v == "cross-site")
        {
            return Err(ApiError::unauthorized());
        }
        let csrf_values: Vec<_> = headers.get_all("x-personal-hub-csrf").iter().collect();
        let csrf = match csrf_values.as_slice() {
            [v] => Some(v.to_str().map_err(|_| ApiError::unauthorized())?.to_owned()),
            [] => None,
            _ => return Err(ApiError::unauthorized()),
        };
        if !program && !discovery && csrf.is_none() {
            return Err(ApiError::unauthorized());
        }
        let context = match (
            headers.get("x-personal-hub-client"),
            headers.get("x-personal-hub-client-proof"),
        ) {
            (None, None) => None,
            (Some(id), Some(proof)) if !program => {
                let id = id.to_str().map_err(|_| ApiError::unauthorized())?;
                let proof = proof.to_str().map_err(|_| ApiError::unauthorized())?;
                if headers.get_all("x-personal-hub-client").iter().count() != 1
                    || headers
                        .get_all("x-personal-hub-client-proof")
                        .iter()
                        .count()
                        != 1
                {
                    return Err(ApiError::unauthorized());
                }
                let proof = proof_digest(id, proof).ok_or_else(ApiError::unauthorized)?;
                Some((id.to_owned(), proof))
            }
            _ => return Err(ApiError::unauthorized()),
        };
        let mut parts = token.split('.');
        let prefix = parts.next();
        let device_id = parts.next().ok_or_else(ApiError::unauthorized)?;
        let secret = parts.next().ok_or_else(ApiError::unauthorized)?;
        if prefix != Some("phub2")
            || !valid_id(device_id)
            || secret.len() != 64
            || !secret
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            || parts.next().is_some()
        {
            return Err(ApiError::unauthorized());
        }
        Ok(Self {
            device_id: device_id.to_owned(),
            digest: digest(token),
            entry: super::entry::cookie_hash(headers),
            program,
            csrf,
            discovery,
            context,
        })
    }

    pub(super) fn authenticate(&self, transaction: &Transaction<'_>) -> Result<Device, ApiError> {
        let current = now();
        // Cache the compiled SQL only. Each execution rebinds this request and
        // reads current session/revocation state in the authorized transaction.
        let stored = transaction
            .prepare_cached(
                "SELECT s.token_hash, (s.revoked OR d.revoked OR s.epoch!=o.epoch OR s.expires_at<=?3 OR s.last_seen<=?3-CASE WHEN s.program=1 THEN 2592000 ELSE 604800 END OR s.program!=?4 OR (s.program=0 AND NOT EXISTS (SELECT 1 FROM browser_entries e WHERE e.id=s.entry_id AND e.token_hash=?5 AND e.expires_at>?3))), d.acknowledged_cursor, d.baseline_required, d.baseline_seen_cursor, s.csrf,d.sync_scope,d.baseline_target,s.last_seen FROM owner_sessions s JOIN devices d ON d.id=s.client_id JOIN owner_access o ON o.singleton=1 AND o.verifier IS NOT NULL WHERE d.id=?1 AND s.token_hash=?2",
            )?
            .query_row(
                rusqlite::params![&self.device_id, self.digest.as_slice(), current, self.program,self.entry],
                |row| {
                    Ok((
                        row.get::<_, Vec<u8>>(0)?,
                        row.get::<_, bool>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, bool>(3)?,
                        row.get::<_, i64>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, Scope>(6)?,
                        row.get::<_, i64>(7)?,
                        row.get::<_, i64>(8)?,
                    ))
                },
            )
            .optional()?;
        // Always compare a fixed-size digest; never compare a raw bearer secret.
        let (
            expected,
            revoked,
            cursor,
            baseline_required,
            baseline_seen_cursor,
            csrf,
            scope,
            target,
            last_seen,
        ) = stored.unwrap_or((
            vec![0; 32],
            true,
            0,
            true,
            -1,
            String::new(),
            Scope::All,
            0,
            0,
        ));
        let matches = bool::from(expected.as_slice().ct_eq(self.digest.as_slice()));
        if !matches || revoked {
            return Err(ApiError::unauthorized());
        }
        if !self.program
            && !self.discovery
            && !bool::from(
                csrf.as_bytes()
                    .ct_eq(self.csrf.as_deref().unwrap_or("").as_bytes()),
            )
        {
            return Err(ApiError::unauthorized());
        }
        let refresh_cutoff = current.saturating_sub(LAST_SEEN_REFRESH_SECONDS);
        if last_seen <= refresh_cutoff {
            transaction
                .prepare_cached(
                    "UPDATE owner_sessions SET last_seen=?1 WHERE token_hash=?2 AND last_seen<=?3",
                )?
                .execute(rusqlite::params![
                    current,
                    self.digest.as_slice(),
                    refresh_cutoff
                ])?;
        }
        let (client_id, cursor, baseline_required, baseline_seen_cursor, scope, target) =
            if let Some((id, proof)) = &self.context {
                let data=transaction.prepare_cached("SELECT token_hash,revoked,acknowledged_cursor,baseline_required,baseline_seen_cursor,sync_scope,baseline_target FROM devices WHERE id=?1")?.query_row([id],|r|Ok((r.get::<_,Vec<u8>>(0)?,r.get::<_,bool>(1)?,r.get::<_,i64>(2)?,r.get::<_,bool>(3)?,r.get::<_,i64>(4)?,r.get::<_,Scope>(5)?,r.get::<_,i64>(6)?))).optional()?.ok_or_else(ApiError::unauthorized)?;
                if data.1 || !bool::from(data.0.as_slice().ct_eq(proof)) {
                    return Err(ApiError::unauthorized());
                }
                // The browser's independent page contexts always retain the all-module contract.
                if !data.5.is_all() {
                    return Err(ApiError::conflict("sync_scope_mismatch"));
                }
                (id.clone(), data.2, data.3, data.4, data.5, data.6)
            } else {
                (
                    self.device_id.clone(),
                    cursor,
                    baseline_required,
                    baseline_seen_cursor,
                    scope,
                    target,
                )
            };
        Ok(Device {
            device_id: client_id,
            acknowledged_cursor: cursor,
            sync_generation: transaction
                .prepare_cached("SELECT generation FROM sync_history WHERE singleton=1")?
                .query_row([], |row| row.get(0))?,
            baseline_required,
            baseline_seen_cursor,
            sync_scope: scope,
            baseline_target: target,
        })
    }
}

/// Recheck the owner session when saving/consuming a one-use OAuth state and
/// again when publishing the external token exchange. The binding comes from
/// an authenticated request or a stored unpredictable state, never a session
/// hash supplied by an unauthenticated remote client.
pub(crate) fn authorize_oauth_session(
    transaction: &Transaction<'_>,
    session_hash: &[u8],
    client_id: &str,
) -> Result<Device, ApiError> {
    if session_hash.len() != 32 || !valid_id(client_id) {
        return Err(ApiError::unauthorized());
    }
    let result = transaction
        .query_row(
            "SELECT d.acknowledged_cursor,d.baseline_required,d.baseline_seen_cursor,h.generation,d.sync_scope,d.baseline_target
         FROM owner_sessions s
         JOIN devices original ON original.id=s.client_id AND original.revoked=0
         JOIN owner_access o ON o.singleton=1 AND o.verifier IS NOT NULL AND o.epoch=s.epoch
         JOIN devices d ON d.id=?2 AND d.revoked=0
         JOIN sync_history h ON h.singleton=1
         WHERE s.token_hash=?1 AND s.revoked=0
         AND (s.program=0 OR s.client_id=?2)
         AND (s.program=1 OR EXISTS (SELECT 1 FROM browser_entries e WHERE e.id=s.entry_id AND e.expires_at>?3))
         AND s.expires_at>?3
         AND s.last_seen>?3-CASE WHEN s.program=1 THEN 2592000 ELSE 604800 END",
            rusqlite::params![session_hash, client_id, now()],
            |row| {
                Ok(Device {
                    device_id: client_id.to_owned(),
                    acknowledged_cursor: row.get(0)?,
                    baseline_required: row.get(1)?,
                    baseline_seen_cursor: row.get(2)?,
                    sync_generation: row.get(3)?,
                    sync_scope: row.get(4)?,
                    baseline_target: row.get(5)?,
                })
            },
        )
        .optional()?;
    result.ok_or_else(ApiError::unauthorized)
}

async fn authorized_with_behavior<T, F>(
    database: Arc<Database>,
    credential: Credential,
    behavior: TransactionBehavior,
    action: F,
) -> Result<T, ApiError>
where
    T: Send + 'static,
    F: FnOnce(&Transaction<'_>, Device) -> Result<T, ApiError> + Send + 'static,
{
    database
        .call("authenticated request", move |connection| {
            let transaction = connection.transaction_with_behavior(behavior)?;
            let result = credential
                .authenticate(&transaction)
                .and_then(|device| action(&transaction, device));
            match result {
                Ok(value) => {
                    transaction.commit()?;
                    Ok(Ok(value))
                }
                Err(error) => Ok(Err(error)), // Drop rolls back, including partial SQL failures.
            }
        })
        .await
        .map_err(|_| ApiError::internal())?
}

/// Authentication, authorization and the operation share a write-locked snapshot.
/// A committed local revocation precedes every subsequently started request.
pub(crate) async fn authorized<T, F>(
    database: Arc<Database>,
    credential: Credential,
    action: F,
) -> Result<T, ApiError>
where
    T: Send + 'static,
    F: FnOnce(&Transaction<'_>, Device) -> Result<T, ApiError> + Send + 'static,
{
    authorized_with_behavior(database, credential, TransactionBehavior::Immediate, action).await
}

/// Read-only endpoints start a deferred transaction, avoiding write locks and
/// journal fsyncs unless `last_seen` throttling triggers an atomic refresh.
pub(crate) async fn authorized_read<T, F>(
    database: Arc<Database>,
    credential: Credential,
    action: F,
) -> Result<T, ApiError>
where
    T: Send + 'static,
    F: FnOnce(&Transaction<'_>, Device) -> Result<T, ApiError> + Send + 'static,
{
    authorized_with_behavior(database, credential, TransactionBehavior::Deferred, action).await
}
