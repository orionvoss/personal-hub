//! Password verification and issuance of an owner session.
use super::{context::ClientContext, digest, password};
use crate::core::{http::ApiError, storage::Database};
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde::Deserialize;
use std::sync::Arc;
use subtle::ConstantTimeEq;
use tokio::sync::Semaphore;

static HASH_WORKERS: Semaphore = Semaphore::const_new(2);
pub(super) const BROWSER_MAX_AGE: i64 = 2_592_000;
const PROGRAM_MAX_AGE: i64 = 7_776_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Login {
    username: String,
    password: String,
    #[serde(default)]
    client: Option<ClientContext>,
    #[serde(default)]
    pub program: bool,
}

pub(super) struct Session {
    pub client: ClientContext,
    pub token: String,
    pub csrf: String,
}

pub(super) async fn login(database: Arc<Database>, input: Login) -> Result<Session, ApiError> {
    let Login {
        username,
        password,
        client,
        program,
    } = input;
    if !password::valid_username(&username) || password.len() > 1024 {
        return Err(ApiError::unauthorized());
    }
    let permit = HASH_WORKERS
        .try_acquire()
        .map_err(|_| ApiError::limited())?;
    let (attempts, account) = database
        .call("reserve login attempt", |connection| {
            let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute(
                "UPDATE owner_login_limit SET
                    attempts=CASE WHEN window_start<=?1-60 THEN 1 ELSE attempts+1 END,
                    window_start=CASE WHEN window_start<=?1-60 THEN ?1 ELSE window_start END",
                [password::now()],
            )?;
            let attempts: i64 = tx.query_row(
                "SELECT attempts FROM owner_login_limit WHERE singleton=1",
                [],
                |row| row.get(0),
            )?;
            let account = tx
                .query_row(
                    "SELECT username,salt,verifier,epoch FROM owner_account WHERE singleton=1",
                    [],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, Vec<u8>>(1)?,
                            row.get::<_, Vec<u8>>(2)?,
                            row.get::<_, i64>(3)?,
                        ))
                    },
                )
                .optional()?;
            tx.commit()?;
            Ok((attempts, account))
        })
        .await
        .map_err(|_| ApiError::internal())?;
    if attempts > 30 {
        return Err(ApiError::limited());
    }
    let Some((owner, salt, verifier, epoch)) = account else {
        return Err(ApiError::unauthorized());
    };
    let matches = tokio::task::spawn_blocking(move || {
        // A disconnect can drop the HTTP future while the hash continues.
        let _permit = permit;
        let actual = password::derive(&password, &salt).map_err(|_| ApiError::internal())?;
        Ok::<_, ApiError>(
            bool::from(actual.as_slice().ct_eq(&verifier))
                & bool::from(owner.as_bytes().ct_eq(username.as_bytes())),
        )
    })
    .await
    .map_err(|_| ApiError::internal())??;
    if !matches {
        return Err(ApiError::unauthorized());
    }
    let client = ClientContext::resolve(client)?;
    let token = format!(
        "phub2.{}.{}",
        client.id,
        password::random().map_err(|_| ApiError::internal())?,
    );
    let csrf = password::random().map_err(|_| ApiError::internal())?;
    let session = Session {
        client,
        token,
        csrf,
    };
    database
        .call("complete owner login", move |connection| {
            let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let current: i64 = tx.query_row(
                "SELECT epoch FROM owner_account WHERE singleton=1", [], |row| row.get(0),
            )?;
            if current != epoch {
                return Ok(Err(ApiError::unauthorized()));
            }
            if let Err(error) = session.client.register(&tx) {
                return Ok(Err(error));
            }
            let now = password::now();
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
