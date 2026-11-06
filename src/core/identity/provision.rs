use rusqlite::{Connection, TransactionBehavior};

pub(super) fn initialize(
    connection: &mut Connection,
    username: &str,
    password: &str,
    replace: bool,
) -> Result<(), String> {
    if !super::password::valid_username(username) {
        return Err("invalid_username".into());
    }
    let mut salt = [0; 16];
    getrandom::fill(&mut salt).map_err(|_| "secure_random_unavailable")?;
    let verifier = super::password::derive(password, &salt)?;
    let tx = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|_| "owner_transaction_unavailable")?;
    let exists: bool = tx
        .query_row("SELECT EXISTS(SELECT 1 FROM owner_account)", [], |r| {
            r.get(0)
        })
        .map_err(|_| "owner_state_unavailable")?;
    if exists != replace {
        return Err(if exists {
            "owner_already_initialized"
        } else {
            "owner_not_initialized"
        }
        .into());
    }
    tx.execute("INSERT INTO owner_account(singleton,username,salt,verifier,epoch) VALUES(1,?1,?2,?3,1) ON CONFLICT(singleton) DO UPDATE SET username=excluded.username,salt=excluded.salt,verifier=excluded.verifier,epoch=owner_account.epoch+1",rusqlite::params![username,salt.as_slice(),verifier.as_slice()]).map_err(|_|"owner_write_unavailable")?;
    if replace {
        tx.execute("UPDATE owner_sessions SET revoked=1", [])
            .map_err(|_| "session_revoke_failed")?;
    }
    tx.execute("UPDATE owner_login_limit SET attempts=0,window_start=0", [])
        .map_err(|_| "login_limit_reset_failed")?;
    tx.commit().map_err(|_| "owner_commit_failed".into())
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
