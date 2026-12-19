//! Sixth built-in module: 「探针」 multi-VPS server monitoring & network quality panel.
//!
//! Uses a completely separate `probe.sqlite3` database so high-frequency monitoring
//! telemetry never enters the five business modules' device sync streams or backup cursor.

pub(crate) mod billing;
pub(crate) mod http;
pub(crate) mod ingest;
pub(crate) mod ip_quality;
pub(crate) mod page;
pub(crate) mod queries;
pub(crate) mod runtime;
pub(crate) mod secrets;
pub(crate) mod storage;
pub(crate) mod traffic;

pub(crate) use runtime::{ProbeRuntime, ProbeState};

use std::{ffi::OsString, path::PathBuf};

pub(crate) enum Command {
    Backup { source: PathBuf, target: PathBuf },
    Restore { source: PathBuf, target: PathBuf },
    Prune { db: PathBuf, older_than_days: u32 },
}

impl Command {
    pub(crate) fn parse(arguments: Vec<OsString>) -> Result<Self, String> {
        let usage = "usage: personal-hub probe [backup <probe.sqlite3> <new-backup.sqlite3> | restore <backup.sqlite3> <new-probe.sqlite3> | prune <probe.sqlite3> <days>]";
        let action = arguments.get(1).and_then(|v| v.to_str());
        match (action, arguments.len()) {
            (Some("backup"), 4) => Ok(Self::Backup {
                source: PathBuf::from(&arguments[2]),
                target: PathBuf::from(&arguments[3]),
            }),
            (Some("restore"), 4) => Ok(Self::Restore {
                source: PathBuf::from(&arguments[2]),
                target: PathBuf::from(&arguments[3]),
            }),
            (Some("prune"), 4) => {
                let days: u32 = arguments[3]
                    .to_str()
                    .ok_or(usage)?
                    .parse()
                    .map_err(|_| usage)?;
                if days == 0 || days > 3650 {
                    return Err(usage.to_owned());
                }
                Ok(Self::Prune {
                    db: PathBuf::from(&arguments[2]),
                    older_than_days: days,
                })
            }
            _ => Err(usage.to_owned()),
        }
    }
}

pub(crate) async fn run_cli(command: Command) -> Result<(), String> {
    tokio::task::spawn_blocking(move || match command {
        Command::Backup { source, target } => {
            storage::backup_probe_db(&source, &target).map(|()| println!("probe backup complete"))
        }
        Command::Restore { source, target } => {
            storage::restore_probe_db(&source, &target).map(|()| println!("probe restore complete"))
        }
        Command::Prune {
            db,
            older_than_days,
        } => {
            let mut conn = rusqlite::Connection::open(&db)
                .map_err(|e| format!("cannot open probe db: {e}"))?;
            let deleted = storage::prune_history_older_than(&mut conn, older_than_days)
                .map_err(|e| format!("cannot prune probe history: {e}"))?;
            println!("probe pruned {deleted} rows older than {older_than_days} days");
            Ok(())
        }
    })
    .await
    .map_err(|_| "probe cli worker failed".to_owned())?
}
