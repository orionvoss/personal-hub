use crate::core::storage::Database;
use std::{ffi::OsString, path::PathBuf};

pub(crate) enum Command {
    Add {
        device_id: String,
        credential_file: PathBuf,
    },
    Revoke {
        device_id: String,
    },
}

impl Command {
    pub(crate) fn parse(arguments: Vec<OsString>) -> Result<Option<Self>, String> {
        if arguments.is_empty() {
            return Ok(None);
        }
        let usage = "usage: personal-hub [device add <device-id> <new-header-file> | device revoke <device-id> | backup create/check/restore ...]";
        let strings: Vec<_> = arguments.iter().map(|value| value.to_str()).collect();
        let id = strings
            .get(2)
            .and_then(|value| *value)
            .filter(|value| super::valid_id(value));
        match (
            strings.first().copied().flatten(),
            strings.get(1).copied().flatten(),
            id,
            arguments.len(),
        ) {
            (Some("device"), Some("add"), Some(id), 4) => Ok(Some(Self::Add {
                device_id: id.to_owned(),
                credential_file: PathBuf::from(&arguments[3]),
            })),
            (Some("device"), Some("revoke"), Some(id), 3) => Ok(Some(Self::Revoke {
                device_id: id.to_owned(),
            })),
            _ => Err(usage.to_owned()),
        }
    }
}

pub(crate) async fn run(database: &Database, command: Command) -> Result<(), String> {
    let message = database
        .call("manage devices", move |connection| {
            Ok(match command {
                Command::Add {
                    device_id,
                    credential_file,
                } => super::provision::add(connection, &device_id, &credential_file)
                    .map(|()| "device registered; credential header file created with mode 0600"),
                Command::Revoke { device_id } => {
                    super::provision::revoke(connection, &device_id).map(|()| "device revoked")
                }
            })
        })
        .await??;
    println!("{message}");
    Ok(())
}
