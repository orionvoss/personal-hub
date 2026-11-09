use rusqlite::{Connection, OptionalExtension, TransactionBehavior};

pub(crate) enum KeyChange {
    Init,
    Convert,
    Rotate,
}

pub(super) fn set_key(connection: &mut Connection, change: KeyChange) -> Result<String, String> {
    let tx = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|_| "owner_transaction_unavailable")?;
    match (change, key_active(&tx)?) {
        (KeyChange::Init, None)
        | (KeyChange::Convert, Some(false))
        | (KeyChange::Rotate, Some(true)) => {}
        (_, Some(false)) => return Err("legacy owner found; run owner convert".into()),
        (KeyChange::Convert, _) => return Err("no legacy owner to convert".into()),
        (KeyChange::Init, _) => return Err("access key already initialized".into()),
        (KeyChange::Rotate, None) => return Err("owner not initialized; run owner init".into()),
    }
    let key = super::key::generate()?;
    let verifier = super::digest(&key);
    tx.execute(
        "INSERT INTO owner_access(singleton,verifier,epoch) VALUES(1,?1,1)
         ON CONFLICT(singleton) DO UPDATE SET verifier=excluded.verifier,epoch=owner_access.epoch+1",
        [verifier.as_slice()],
    )
    .map_err(|_| "owner_write_unavailable")?;
    tx.execute("UPDATE owner_sessions SET revoked=1 WHERE revoked=0", [])
        .map_err(|_| "session_revoke_failed")?;
    tx.execute("UPDATE owner_login_limit SET attempts=0,window_start=0", [])
        .map_err(|_| "login_limit_reset_failed")?;
    tx.commit().map_err(|_| "owner_commit_failed")?;
    Ok(key)
}

pub(super) fn key_active(connection: &Connection) -> Result<Option<bool>, String> {
    connection
        .query_row(
            "SELECT verifier IS NOT NULL FROM owner_access WHERE singleton=1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|_| "owner_state_unavailable".into())
}
pub(super) fn revoke(connection: &mut Connection, device_id: &str) -> Result<(), String> {
    let tx = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|_| "cannot begin client revocation")?;
    if tx
        .execute("UPDATE devices SET revoked=1 WHERE id=?1", [device_id])
        .map_err(|_| "cannot revoke client")?
        == 0
    {
        return Err("unknown client ID".into());
    }
    tx.execute(
        "UPDATE owner_sessions SET revoked=1 WHERE client_id=?1",
        [device_id],
    )
    .map_err(|_| "cannot revoke sessions")?;
    tx.commit().map_err(|_| "cannot commit revocation".into())
}
