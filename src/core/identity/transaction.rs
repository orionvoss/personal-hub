use super::{Credential, Device};
use crate::core::{http::ApiError, storage::Database};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};
use std::sync::Arc;
use subtle::ConstantTimeEq;

impl Credential {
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
