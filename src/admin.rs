use std::{
    ffi::OsString,
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use rusqlite::{Connection, TransactionBehavior};

use crate::{auth, storage::Database};

pub enum Command {
    Add {
        device_id: String,
        credential_file: PathBuf,
    },
    Revoke {
        device_id: String,
    },
}

impl Command {
    pub fn parse(arguments: Vec<OsString>) -> Result<Option<Self>, String> {
        if arguments.is_empty() {
            return Ok(None);
        }
        let usage = "usage: personal-hub [device add <device-id> <new-header-file> | device revoke <device-id> | backup create/check/restore ...]";
        let strings: Vec<_> = arguments.iter().map(|value| value.to_str()).collect();
        let id = strings
            .get(2)
            .and_then(|value| *value)
            .filter(|value| auth::valid_id(value));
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

pub async fn run(database: &Database, command: Command) -> Result<(), String> {
    let message = database
        .call("manage devices", move |connection| {
            Ok(match command {
                Command::Add {
                    device_id,
                    credential_file,
                } => add(connection, &device_id, &credential_file)
                    .map(|()| "device registered; credential header file created with mode 0600"),
                Command::Revoke { device_id } => {
                    revoke(connection, &device_id).map(|()| "device revoked")
                }
            })
        })
        .await??;
    println!("{message}");
    Ok(())
}

// If any file write/SQL/commit fails, remove only the file created by this operation.
// A process crash before DB commit can leave an unusable header file; never overwrite it.
struct PendingFile {
    path: PathBuf,
    committed: bool,
}

impl Drop for PendingFile {
    fn drop(&mut self) {
        if !self.committed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn add(connection: &mut Connection, device_id: &str, path: &Path) -> Result<(), String> {
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|_| "cannot begin device registration")?;
    let exists: bool = transaction
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM devices WHERE id=?1)",
            [device_id],
            |row| row.get(0),
        )
        .map_err(|_| "cannot inspect device registration")?;
    if exists {
        return Err(
            "device ID already exists (including revoked devices); use a new ID".to_owned(),
        );
    }
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| "secure random source unavailable")?;
    let secret: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    let token = format!("phub1.{device_id}.{secret}");

    // create_new refuses existing paths and symlinks; no credential is sent to stdout.
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)
        .map_err(|_| "cannot create new credential file; parent must exist and destination must be unused")?;
    let mut pending = PendingFile {
        path: path.to_owned(),
        committed: false,
    };
    writeln!(file, "Authorization: Bearer {token}")
        .and_then(|()| file.sync_all())
        .map_err(|_| "cannot persist credential file")?;
    transaction
        .execute(
            "INSERT INTO devices (id, token_hash, baseline_required)
             SELECT ?1, ?2, restored_from_generation IS NOT NULL FROM sync_history WHERE singleton=1",
            (device_id, auth::digest(&token).as_slice()),
        )
        .map_err(|_| "cannot persist device registration")?;
    transaction
        .commit()
        .map_err(|_| "cannot commit device registration")?;
    pending.committed = true;
    Ok(())
}

fn revoke(connection: &mut Connection, device_id: &str) -> Result<(), String> {
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|_| "cannot begin device revocation")?;
    let count = transaction
        .execute("UPDATE devices SET revoked=1 WHERE id=?1", [device_id])
        .map_err(|_| "cannot revoke device")?;
    if count == 0 {
        return Err("unknown device ID".to_owned());
    }
    transaction
        .commit()
        .map_err(|_| "cannot commit device revocation")?;
    Ok(())
}
