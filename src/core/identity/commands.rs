use super::provision::{self, KeyChange};
use crate::core::storage::Database;
use std::{
    ffi::OsString,
    io::{self, IsTerminal, Write},
    path::Path,
};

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
            ["device", "revoke", id] if super::valid_id(id) => Self::Revoke {
                device_id: (*id).to_owned(),
            },
            _ => return Err("usage: personal-hub [owner init/convert/rotate/status/revoke-all | device revoke <client-id> | backup ... | mcp ...]".into()),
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
                Ok(provision::set_key(connection, change))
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
                Command::Revoke { device_id } => provision::revoke(connection, &device_id)
                    .map(|()| "client access revoked; history and receipts retained"),
                Command::Status => provision::key_active(connection).map(|active| match active {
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
