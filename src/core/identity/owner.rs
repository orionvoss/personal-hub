//! Owner access key generation, CLI provisioning and device/session revocation.
use super::{digest, key::auth_key, valid_id};
use crate::core::storage::Database;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use std::{
    ffi::OsString,
    io::{self, IsTerminal, Read, Write},
    path::Path,
};
use zeroize::Zeroizing;

const PREFIX: &str = "phubk2_";
const LENGTH: usize = PREFIX.len() + 64;

fn generate_key() -> Result<String, String> {
    Ok(format!("{PREFIX}{}", random_hex()?))
}

fn valid_key(key: &str) -> bool {
    key.strip_prefix(PREFIX).is_some_and(|secret| {
        secret.len() == 64
            && secret
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

pub(crate) fn read_auth_key(stdin: bool) -> Result<String, String> {
    let key = Zeroizing::new(if stdin {
        let mut text = String::new();
        let limit = (LENGTH + 3) as u64; // A complete key, optional CRLF, and an overflow byte.
        let read = io::stdin()
            .take(limit)
            .read_to_string(&mut text)
            .map_err(|_| "access_key_input_unavailable")?;
        if read as u64 == limit {
            return Err("invalid_access_key_input".into());
        }
        text
    } else {
        rpassword::prompt_password("Access key: ").map_err(|_| "access_key_input_unavailable")?
    });
    let key = key.strip_suffix('\n').unwrap_or(&key);
    let key = key.strip_suffix('\r').unwrap_or(key);
    if !valid_key(key) {
        return Err("invalid_access_key_input".into());
    }
    Ok(auth_key(key))
}

pub(super) fn random_hex() -> Result<String, String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| "secure_random_unavailable")?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

pub(crate) enum KeyChange {
    Init,
    Convert,
    Rotate,
}

fn set_key(connection: &mut Connection, change: KeyChange) -> Result<String, String> {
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
    let key = generate_key()?;
    let verifier = digest(&auth_key(&key));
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

fn key_active(connection: &Connection) -> Result<Option<bool>, String> {
    connection
        .query_row(
            "SELECT verifier IS NOT NULL FROM owner_access WHERE singleton=1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|_| "owner_state_unavailable".into())
}

fn revoke(connection: &mut Connection, device_id: &str) -> Result<(), String> {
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

pub(crate) enum Command {
    SetKey(KeyChange),
    Status,
    Revoke { device_id: String },
    RevokeAll,
}

impl Command {
    pub(crate) fn parse(arguments: Vec<OsString>) -> Result<Option<Self>, String> {
        if arguments.is_empty() {
            return Ok(None);
        }
        let args: Vec<_> = arguments.iter().map(|s| s.to_str().unwrap_or("")).collect();
        let command = match args.as_slice() {
            ["owner", "init"] => Self::SetKey(KeyChange::Init),
            ["owner", "convert"] => Self::SetKey(KeyChange::Convert),
            ["owner", "rotate"] => Self::SetKey(KeyChange::Rotate),
            ["owner", "status"] => Self::Status,
            ["owner", "revoke-all"] => Self::RevokeAll,
            ["device", "revoke", id] if valid_id(id) => Self::Revoke {
                device_id: (*id).to_owned(),
            },
            _ => {
                return Err(
                    "usage: personal-hub [owner init/convert/rotate/status/revoke-all | device revoke <client-id> | backup ... | mcp ...]".into(),
                );
            }
        };
        if std::env::var_os("PERSONAL_HUB_DB_PATH").is_none() {
            return Err("owner management requires explicit PERSONAL_HUB_DB_PATH".into());
        }
        Ok(Some(command))
    }

    pub(crate) fn preflight(&self, path: &Path) -> Result<(), String> {
        if let Self::SetKey(change) = self {
            if !io::stdout().is_terminal() {
                return Err("a local output terminal is required to display the access key".into());
            }
            if !matches!(change, KeyChange::Init) && !path.is_file() {
                return Err("owner convert/rotate requires an existing database file".into());
            }
        }
        Ok(())
    }
}

pub(crate) async fn run(database: &Database, command: Command) -> Result<(), String> {
    if let Command::SetKey(change) = command {
        let key = database
            .call("manage owner access key", move |connection| {
                Ok(set_key(connection, change))
            })
            .await??;
        let mut terminal = io::stdout().lock();
        return writeln!(terminal, "{key}")
            .and_then(|()| terminal.flush())
            .map_err(|_| {
                "access key committed; run owner rotate if terminal output was lost".into()
            });
    }
    let message = database
        .call("manage owner access", move |connection| {
            Ok(match command {
                Command::SetKey(_) => unreachable!(),
                Command::Revoke { device_id } => revoke(connection, &device_id)
                    .map(|()| "client access revoked; history and receipts retained"),
                Command::Status => key_active(connection).map(|active| match active {
                    Some(true) => "owner access key initialized",
                    Some(false) => "legacy owner found; run owner convert",
                    None => "owner not initialized; run owner init",
                }),
                Command::RevokeAll => connection
                    .execute("UPDATE owner_sessions SET revoked=1 WHERE revoked=0", [])
                    .map(|_| "all login sessions revoked; sync progress retained")
                    .map_err(|_| "session_revoke_failed".into()),
            })
        })
        .await??;
    println!("{message}");
    Ok(())
}
