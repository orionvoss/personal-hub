use std::sync::Arc;

use axum::http::{HeaderMap, header::AUTHORIZATION};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};
use serde::Serialize;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::{http::ApiError, storage::Database};

#[derive(Serialize)]
pub struct Device {
    pub device_id: String,
    pub acknowledged_cursor: i64,
    pub sync_generation: String,
    pub baseline_required: bool,
    #[serde(skip)]
    pub baseline_seen_cursor: i64,
}

// Neither Debug nor Serialize: credentials must never appear in diagnostics.
pub struct Credential {
    device_id: String,
    digest: [u8; 32],
}

pub fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
}

pub fn digest(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

impl Credential {
    pub fn from_headers(headers: &HeaderMap) -> Result<Self, ApiError> {
        let mut values = headers.get_all(AUTHORIZATION).iter();
        let value = values.next().ok_or_else(ApiError::unauthorized)?;
        if values.next().is_some() {
            return Err(ApiError::unauthorized());
        }
        let value = value.to_str().map_err(|_| ApiError::unauthorized())?;
        let (scheme, token) = value.split_once(' ').ok_or_else(ApiError::unauthorized)?;
        if !scheme.eq_ignore_ascii_case("Bearer") {
            return Err(ApiError::unauthorized());
        }
        let mut parts = token.split('.');
        let prefix = parts.next();
        let device_id = parts.next().ok_or_else(ApiError::unauthorized)?;
        let secret = parts.next().ok_or_else(ApiError::unauthorized)?;
        if prefix != Some("phub1")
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
        })
    }

    fn authenticate(&self, transaction: &Transaction<'_>) -> Result<Device, ApiError> {
        let stored = transaction
            .query_row(
                "SELECT token_hash, revoked, acknowledged_cursor, baseline_required, baseline_seen_cursor FROM devices WHERE id=?1",
                [&self.device_id],
                |row| {
                    Ok((
                        row.get::<_, Vec<u8>>(0)?,
                        row.get::<_, bool>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, bool>(3)?,
                        row.get::<_, i64>(4)?,
                    ))
                },
            )
            .optional()?;
        // Always compare a fixed-size digest; never compare a raw bearer secret.
        let (expected, revoked, cursor, baseline_required, baseline_seen_cursor) =
            stored.unwrap_or((vec![0; 32], true, 0, true, -1));
        let matches = bool::from(expected.as_slice().ct_eq(self.digest.as_slice()));
        if !matches || revoked {
            return Err(ApiError::unauthorized());
        }
        Ok(Device {
            device_id: self.device_id.clone(),
            acknowledged_cursor: cursor,
            sync_generation: transaction.query_row(
                "SELECT generation FROM sync_history WHERE singleton=1",
                [],
                |row| row.get(0),
            )?,
            baseline_required,
            baseline_seen_cursor,
        })
    }
}

/// Authentication, authorization and the operation share a write-locked snapshot.
/// A committed local revocation precedes every subsequently started request.
pub async fn authorized<T, F>(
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
