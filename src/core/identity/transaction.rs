use super::{Credential, Device, Scope};
use crate::core::{http::ApiError, storage::Database};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};
use std::sync::Arc;
use subtle::ConstantTimeEq;

/// Recheck the owner session when saving/consuming a one-use OAuth state and
/// again when publishing the external token exchange. The binding comes from
/// an authenticated request or a stored unpredictable state, never a session
/// hash supplied by an unauthenticated remote client.
pub(crate) fn authorize_oauth_session(
    transaction: &Transaction<'_>,
    session_hash: &[u8],
    client_id: &str,
) -> Result<Device, ApiError> {
    if session_hash.len() != 32 || !super::valid_id(client_id) {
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
         AND s.expires_at>?3
         AND s.last_seen>?3-CASE WHEN s.program=1 THEN 2592000 ELSE 604800 END",
            rusqlite::params![session_hash, client_id, super::now()],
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

impl Credential {
    pub(super) fn authenticate(&self, transaction: &Transaction<'_>) -> Result<Device, ApiError> {
        // Cache the compiled SQL only. Each execution rebinds this request and
        // reads current session/revocation state in the authorized transaction.
        let stored = transaction
            .prepare_cached(
                "SELECT s.token_hash, (s.revoked OR d.revoked OR s.epoch!=o.epoch OR s.expires_at<=?3 OR s.last_seen<=?3-CASE WHEN s.program=1 THEN 2592000 ELSE 604800 END OR s.program!=?4), d.acknowledged_cursor, d.baseline_required, d.baseline_seen_cursor, s.csrf,d.sync_scope,d.baseline_target FROM owner_sessions s JOIN devices d ON d.id=s.client_id JOIN owner_access o ON o.singleton=1 AND o.verifier IS NOT NULL WHERE d.id=?1 AND s.token_hash=?2",
            )?
            .query_row(
                rusqlite::params![&self.device_id,self.digest.as_slice(),super::now(),self.program],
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
        ) = stored.unwrap_or((vec![0; 32], true, 0, true, -1, String::new(), Scope::All, 0));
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
        transaction
            .prepare_cached(
                "UPDATE owner_sessions SET last_seen=max(last_seen,?1) WHERE token_hash=?2",
            )?
            .execute(rusqlite::params![super::now(), self.digest.as_slice()])?;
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
    database
        .call("authenticated request", move |connection| {
            let transaction =
                connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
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
