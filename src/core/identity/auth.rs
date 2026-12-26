//! Request credential extraction, session verification, and write-locked transactions.
use super::{OwnerContext, valid_id};
use crate::core::{config, http::ApiError, storage::Database};
use axum::http::{
    HeaderMap,
    header::{AUTHORIZATION, COOKIE},
};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use subtle::ConstantTimeEq;

const LAST_SEEN_REFRESH_SECONDS: i64 = 300;

// Neither Debug nor Serialize: credentials must never appear in diagnostics.
pub(crate) struct Credential {
    pub(super) receipt_namespace: String,
    pub(super) digest: [u8; 32],
    pub(super) program: bool,
    entry: Option<[u8; 32]>,
    pub(super) csrf: Option<String>,
    pub(super) discovery: bool,
}

// Retained behind a short-lived capability after authenticating a browser POST.
pub(crate) struct BrowserBinding {
    digest: [u8; 32],
}

impl BrowserBinding {
    pub(crate) fn credential(&self, headers: &HeaderMap) -> Result<Credential, ApiError> {
        let credential = Credential::discovery(headers)?;
        if credential.program || !bool::from(credential.digest.ct_eq(&self.digest)) {
            return Err(ApiError::unauthorized());
        }
        Ok(credential)
    }
}

pub(super) fn digest(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

pub(super) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

pub(super) fn browser_cookie_name() -> &'static str {
    if config::origins().public.is_some() {
        "__Host-phub_session"
    } else {
        "phub_session"
    }
}

pub(super) fn has_browser_session_cookie(headers: &HeaderMap) -> bool {
    let cookie_name = browser_cookie_name();
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|v| v.trim().split_once('='))
        .any(|(name, _)| name == cookie_name)
}

pub(super) enum ShellState {
    Denied,
    EntryOnly,
    LoggedIn { renewed_entry: bool },
}

pub(super) fn check_browser_shell(
    conn: &mut Connection,
    entry_hash: [u8; 32],
    credential: Option<Credential>,
) -> rusqlite::Result<ShellState> {
    let current = now();
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let entry: Option<(i64, i64)> = tx
        .query_row(
            "SELECT id, expires_at FROM browser_entries WHERE token_hash=?1 AND agent IS NOT NULL AND expires_at>?2",
            rusqlite::params![entry_hash.as_slice(), current],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((entry_id, entry_expires)) = entry else {
        return Ok(ShellState::Denied);
    };
    let Some(cred) = credential else {
        return Ok(ShellState::EntryOnly);
    };
    let valid: Option<(Vec<u8>, bool, Option<i64>)> = tx
        .prepare_cached(
            "SELECT s.token_hash,
                    (s.revoked OR s.epoch!=o.epoch OR s.expires_at<=?3
                     OR s.last_seen<=?3-604800),
                    s.entry_id
             FROM owner_sessions s
             JOIN owner_access o ON o.singleton=1 AND o.verifier IS NOT NULL
             WHERE s.receipt_namespace=?1 AND s.token_hash=?2 AND s.program=0",
        )?
        .query_row(
            rusqlite::params![&cred.receipt_namespace, cred.digest.as_slice(), current],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((expected, invalid, session_entry_id)) = valid else {
        return Ok(ShellState::EntryOnly);
    };
    if invalid
        || session_entry_id != Some(entry_id)
        || !bool::from(expected.as_slice().ct_eq(cred.digest.as_slice()))
    {
        return Ok(ShellState::EntryOnly);
    }
    let renewed_entry =
        super::entry::maybe_renew_in_tx(&tx, entry_id, &entry_hash, entry_expires, current)?;
    if renewed_entry {
        tx.commit()?;
    }
    Ok(ShellState::LoggedIn { renewed_entry })
}

impl Credential {
    pub(crate) fn browser_binding(&self) -> Result<BrowserBinding, ApiError> {
        if self.program || self.discovery {
            return Err(ApiError::unauthorized());
        }
        Ok(BrowserBinding {
            digest: self.digest,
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
        let mut parts = token.split('.');
        let prefix = parts.next();
        let receipt_namespace = parts.next().ok_or_else(ApiError::unauthorized)?;
        let secret = parts.next().ok_or_else(ApiError::unauthorized)?;
        if prefix != Some("phub2")
            || !valid_id(receipt_namespace)
            || secret.len() != 64
            || !secret
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            || parts.next().is_some()
        {
            return Err(ApiError::unauthorized());
        }
        Ok(Self {
            receipt_namespace: receipt_namespace.to_owned(),
            digest: digest(token),
            entry: super::entry::cookie_hash(headers),
            program,
            csrf,
            discovery,
        })
    }

    fn authenticate(
        &self,
        transaction: &Transaction<'_>,
        allow_entry_renewal: bool,
        can_write: bool,
    ) -> Result<Option<(OwnerContext, bool)>, ApiError> {
        let current = now();
        // Cache the compiled SQL only. Each execution rebinds this request and
        // reads current session/revocation state in the authorized transaction.
        let stored = transaction
            .prepare_cached(
                "SELECT s.token_hash,
                        (s.revoked OR s.epoch!=o.epoch OR s.expires_at<=?3
                         OR s.last_seen<=?3-CASE WHEN s.program=1 THEN 2592000 ELSE 604800 END
                         OR s.program!=?4),
                        s.csrf, s.last_seen,
                        e.id, e.token_hash, e.expires_at, h.generation
                 FROM owner_sessions s
                 JOIN database_state h ON h.singleton=1
                 JOIN owner_access o ON o.singleton=1 AND o.verifier IS NOT NULL
                 LEFT JOIN browser_entries e ON e.id=s.entry_id AND e.agent IS NOT NULL
                 WHERE s.receipt_namespace=?1 AND s.token_hash=?2",
            )?
            .query_row(
                rusqlite::params![
                    &self.receipt_namespace,
                    self.digest.as_slice(),
                    current,
                    self.program
                ],
                |row| {
                    Ok((
                        row.get::<_, Vec<u8>>(0)?,
                        row.get::<_, bool>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, Option<i64>>(4)?,
                        row.get::<_, Option<Vec<u8>>>(5)?,
                        row.get::<_, Option<i64>>(6)?,
                        row.get::<_, String>(7)?,
                    ))
                },
            )
            .optional()?;
        // Always compare a fixed-size digest; never compare a raw bearer secret.
        let (
            expected,
            revoked,
            csrf,
            last_seen,
            entry_id,
            entry_stored_hash,
            entry_expires,
            generation,
        ) = stored.unwrap_or((
            vec![0; 32],
            true,
            String::new(),
            0,
            None,
            None,
            None,
            String::new(),
        ));
        let matches = bool::from(expected.as_slice().ct_eq(self.digest.as_slice()));
        if !matches || revoked {
            return Err(ApiError::unauthorized());
        }
        let verified_entry = if !self.program {
            let (Some(req_hash), Some(eid), Some(stored_hash), Some(expires_at)) =
                (self.entry, entry_id, entry_stored_hash, entry_expires)
            else {
                return Err(ApiError::entry_denied());
            };
            if expires_at <= current {
                return Err(ApiError::entry_denied());
            }
            if !bool::from(stored_hash.as_slice().ct_eq(&req_hash)) {
                // Let entry::gate reject invalid/revoked cookies with 404 while keeping
                // valid-entry/wrong-session mismatches as 401 (matching GET /mail -> 303).
                return Err(ApiError::unauthorized());
            }
            Some((eid, req_hash, expires_at))
        } else {
            None
        };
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
        if !can_write
            && (last_seen <= refresh_cutoff
                || (allow_entry_renewal
                    && verified_entry.is_some_and(|(_, _, expires)| {
                        expires < current.saturating_add(super::entry::RENEW_WINDOW)
                    })))
        {
            return Ok(None);
        }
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
        let renewed =
            if allow_entry_renewal && let Some((eid, req_hash, expires_at)) = verified_entry {
                super::entry::maybe_renew_in_tx(transaction, eid, &req_hash, expires_at, current)?
            } else {
                false
            };
        Ok(Some((
            OwnerContext {
                csrf: self.discovery.then_some(csrf),
                receipt_namespace: self.receipt_namespace.clone(),
                sync_generation: generation,
            },
            renewed,
        )))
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
) -> Result<OwnerContext, ApiError> {
    if session_hash.len() != 32 || !valid_id(client_id) {
        return Err(ApiError::unauthorized());
    }
    let result = transaction
        .query_row(
            "SELECT h.generation
         FROM owner_sessions s
         JOIN owner_access o ON o.singleton=1 AND o.verifier IS NOT NULL AND o.epoch=s.epoch
         JOIN database_state h ON h.singleton=1
         WHERE s.token_hash=?1 AND s.revoked=0
         AND s.receipt_namespace=?2
         AND (s.program=1 OR EXISTS (SELECT 1 FROM browser_entries e WHERE e.id=s.entry_id AND e.expires_at>?3))
         AND s.expires_at>?3
         AND s.last_seen>?3-CASE WHEN s.program=1 THEN 2592000 ELSE 604800 END",
            rusqlite::params![session_hash, client_id, now()],
            |row| {
                Ok(OwnerContext {
                    csrf: None,
                    receipt_namespace: client_id.to_owned(),
                    sync_generation: row.get(0)?,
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
    allow_entry_renewal: bool,
    action: F,
) -> Result<T, ApiError>
where
    T: Send + 'static,
    F: FnOnce(&Transaction<'_>, OwnerContext) -> Result<T, ApiError> + Send + 'static,
{
    let is_browser = !credential.program;
    let outcome = database
        .call("authenticated request", move |connection| {
            let mut behavior = behavior;
            let (transaction, device, renewed) = loop {
                let writable = !matches!(behavior, TransactionBehavior::Deferred);
                let tx = connection.transaction_with_behavior(behavior)?;
                match credential.authenticate(&tx, allow_entry_renewal, writable) {
                    Err(e) => return Ok(Err(e)),
                    Ok(Some((device, renewed))) => break (tx, device, renewed),
                    // Never upgrade a WAL read snapshot. Recheck all credentials
                    // under the writer lock before running the action exactly once.
                    Ok(None) => {
                        tx.rollback()?;
                        behavior = TransactionBehavior::Immediate;
                    }
                }
            };
            let result = action(&transaction, device).map(|v| (v, renewed));
            match result {
                Ok((value, renewed)) => {
                    transaction.commit()?;
                    Ok(Ok((value, renewed)))
                }
                Err(error) => Ok(Err(error)), // Drop rolls back, including partial SQL failures.
            }
        })
        .await
        .map_err(|_| ApiError::internal())??;
    if is_browser {
        super::entry::note_verified(outcome.1);
    }
    Ok(outcome.0)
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
    F: FnOnce(&Transaction<'_>, OwnerContext) -> Result<T, ApiError> + Send + 'static,
{
    authorized_with_behavior(
        database,
        credential,
        TransactionBehavior::Immediate,
        true,
        action,
    )
    .await
}

pub(super) async fn authorized_without_entry_renewal<T, F>(
    database: Arc<Database>,
    credential: Credential,
    action: F,
) -> Result<T, ApiError>
where
    T: Send + 'static,
    F: FnOnce(&Transaction<'_>, OwnerContext) -> Result<T, ApiError> + Send + 'static,
{
    authorized_with_behavior(
        database,
        credential,
        TransactionBehavior::Immediate,
        false,
        action,
    )
    .await
}

/// Reserve the writer only when authentication requires a refresh.
pub(crate) async fn authorized_read<T, F>(
    database: Arc<Database>,
    credential: Credential,
    action: F,
) -> Result<T, ApiError>
where
    T: Send + 'static,
    F: FnOnce(&Transaction<'_>, OwnerContext) -> Result<T, ApiError> + Send + 'static,
{
    authorized_with_behavior(
        database,
        credential,
        TransactionBehavior::Deferred,
        true,
        action,
    )
    .await
}
