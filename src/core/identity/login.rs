//! Exchange the owner's high-entropy key for a revocable session.
use super::{Scope, context::ClientContext, digest, key, now};
use crate::core::{http::ApiError, storage::Database};
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde::Deserialize;
use std::sync::Arc;
use subtle::ConstantTimeEq;
use tokio::sync::Semaphore;

static LOGIN_WORKERS: Semaphore = Semaphore::const_new(2);
pub(super) const BROWSER_MAX_AGE: i64 = 2_592_000;
const PROGRAM_MAX_AGE: i64 = 7_776_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Login {
    access_key: String,
    #[serde(default)]
    client: Option<ClientContext>,
    #[serde(default)]
    pub program: bool,
    #[serde(default)]
    sync_scope: Scope,
}

pub(super) struct Session {
    pub client: ClientContext,
    pub token: String,
    pub csrf: String,
    pub sync_scope: Scope,
}

pub(super) async fn login(database: Arc<Database>, input: Login) -> Result<Session, ApiError> {
    if !input.sync_scope.is_all() && !input.program {
        return Err(ApiError::bad_request(
            "module_sync_requires_program_session",
        ));
    }
    let permit = LOGIN_WORKERS
        .try_acquire()
        .map_err(|_| ApiError::limited())?;
    database
        .call("exchange owner access key", move |connection| {
            let _permit = permit;
            let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let now = now();
            let attempts: i64 = tx.query_row(
                "UPDATE owner_login_limit SET
                    attempts=CASE WHEN window_start<=?1-60 THEN 1 WHEN attempts<31 THEN attempts+1 ELSE attempts END,
                    window_start=CASE WHEN window_start<=?1-60 THEN ?1 ELSE window_start END
                 WHERE singleton=1 RETURNING attempts",
                [now],
                |row| row.get(0),
            )?;
            // Count attempts even if the supplied client context cannot be used.
            tx.commit()?;
            if attempts > 30 {
                return Ok(Err(ApiError::limited()));
            }
            let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let verifier = tx
                .query_row(
                    "SELECT verifier,epoch FROM owner_access WHERE singleton=1 AND verifier IS NOT NULL",
                    [],
                    |row| Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, i64>(1)?)),
                )
                .optional()?;
            let epoch = verifier.and_then(|(expected, epoch)| {
                let matches = bool::from(expected.as_slice().ct_eq(&digest(&input.access_key)));
                (matches && key::valid(&input.access_key)).then_some(epoch)
            });
            let Some(epoch) = epoch else {
                return Ok(Err(ApiError::unauthorized()));
            };
            let client = match ClientContext::resolve(input.client) {
                Ok(client) => client,
                Err(error) => return Ok(Err(error)),
            };
            if let Err(error) = client.register(&tx, input.sync_scope) {
                return Ok(Err(error));
            }
            let (Ok(secret), Ok(csrf)) = (key::random(), key::random()) else {
                return Ok(Err(ApiError::internal()));
            };
            let session = Session {
                token: format!("phub2.{}.{secret}", client.id),
                csrf,
                client,
                sync_scope: input.sync_scope,
            };
            let program = input.program;
            let expires = now + if program { PROGRAM_MAX_AGE } else { BROWSER_MAX_AGE };
            tx.execute(
                "INSERT INTO owner_sessions(token_hash,client_id,epoch,program,csrf,created_at,last_seen,expires_at)
                 VALUES(?1,?2,?3,?4,?5,?6,?6,?7)",
                params![digest(&session.token).as_slice(), session.client.id, epoch, program, session.csrf, now, expires],
            )?;
            tx.commit()?;
            Ok(Ok(session))
        })
        .await
        .map_err(|_| ApiError::internal())?
}
