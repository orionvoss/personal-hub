//! A recovery proof selects a sync identity after owner authentication.
use super::{Scope, digest, key, valid_id};
use crate::core::{http::ApiError, sync::valid_generation};
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ClientContext {
    pub id: String,
    secret: String,
}

pub(super) fn proof_digest(id: &str, secret: &str) -> Option<[u8; 32]> {
    (valid_id(id) && valid_generation(secret))
        .then(|| digest(&format!("client-v1\0{id}\0{secret}")))
}

impl ClientContext {
    pub(super) fn resolve(input: Option<Self>) -> Result<Self, ApiError> {
        let context = match input {
            Some(context) => context,
            None => Self {
                id: key::random().map_err(|_| ApiError::internal())?,
                secret: key::random().map_err(|_| ApiError::internal())?,
            },
        };
        if !valid_id(&context.id) || !valid_generation(&context.secret) {
            return Err(ApiError::bad_request("invalid_client_context"));
        }
        Ok(context)
    }

    pub(super) fn register(&self, tx: &Transaction<'_>, scope: Scope) -> Result<(), ApiError> {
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
