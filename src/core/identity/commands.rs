use crate::core::storage::Database;
use std::ffi::OsString;

pub(crate) enum Command {
    Initialize {
        username: String,
        stdin: bool,
        replace: bool,
    },
    Status,
    Revoke {
        device_id: String,
    },
    RevokeAll,
}
impl Command {
    pub(crate) fn parse(arguments: Vec<OsString>) -> Result<Option<Self>, String> {
        if arguments.is_empty() {
            return Ok(None);
        }
        let args: Vec<_> = arguments.iter().map(|s| s.to_str().unwrap_or("")).collect();
        let command=match args.as_slice() {
            ["owner","init",username] => Self::Initialize{username:username.to_string(),stdin:false,replace:false},
            ["owner","init",username,"--password-stdin"] => Self::Initialize{username:username.to_string(),stdin:true,replace:false},
            ["owner","reset-password",username] => Self::Initialize{username:username.to_string(),stdin:false,replace:true},
            ["owner","reset-password",username,"--password-stdin"] => Self::Initialize{username:username.to_string(),stdin:true,replace:true},
            ["owner","status"]=>Self::Status,
            ["owner","revoke-all"]=>Self::RevokeAll,
            ["device","revoke",id] if super::valid_id(id)=>Self::Revoke{device_id:id.to_string()},
            _=>return Err("usage: personal-hub [owner init/reset-password <username> [--password-stdin] | owner status/revoke-all | device revoke <client-id> | backup ... | mcp ...]".into()),
        };
        if std::env::var_os("PERSONAL_HUB_DB_PATH").is_none() {
            return Err("owner management requires explicit PERSONAL_HUB_DB_PATH".into());
        }
        Ok(Some(command))
    }
}
pub(crate) async fn run(database: &Database, command: Command) -> Result<(), String> {
    let password = if let Command::Initialize { stdin, .. } = &command {
        Some(super::password::read(*stdin)?)
    } else {
        None
    };
    let message = database
        .call("manage owner access", move |connection| {
            Ok(match command {
                Command::Initialize {
                    username, replace, ..
                } => super::provision::initialize(
                    connection,
                    &username,
                    password.as_deref().unwrap(),
                    replace,
                )
                .map(|()| "owner account saved; login with username and password"),
                Command::Revoke { device_id } => super::provision::revoke(connection, &device_id)
                    .map(|()| "client access revoked; history and receipts retained"),
                Command::Status => connection
                    .query_row("SELECT EXISTS(SELECT 1 FROM owner_account)", [], |r| {
                        r.get::<_, bool>(0)
                    })
                    .map(|v| {
                        if v {
                            "owner initialized"
                        } else {
                            "owner not initialized; local initialization required"
                        }
                    })
                    .map_err(|_| "owner_status_unavailable".into()),
                Command::RevokeAll => connection
                    .execute("UPDATE owner_sessions SET revoked=1", [])
                    .map(|_| "all login sessions revoked; sync progress retained")
                    .map_err(|_| "session_revoke_failed".into()),
            })
        })
        .await??;
    println!("{message}");
    Ok(())
}
