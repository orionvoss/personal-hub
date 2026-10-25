use super::{create::create, error::Context, restore::restore, verify::check};
use std::{ffi::OsString, os::unix::ffi::OsStrExt, path::PathBuf};
use tokio::task::spawn_blocking;

pub(crate) enum Command {
    Create { source: PathBuf, target: PathBuf },
    Check { source: PathBuf },
    Restore { source: PathBuf, target: PathBuf },
}

impl Command {
    pub(crate) fn parse(arguments: Vec<OsString>) -> Result<Self, String> {
        let usage = "usage: personal-hub backup [create <existing-db> <new-backup-directory> | check <backup-directory> | restore <backup-directory> <new-restore-directory>]";
        let action = arguments.get(1).and_then(|value| value.to_str());
        // Paths are positional filesystem paths, never interpreted as SQLite URIs.
        if arguments.iter().skip(2).any(|value| {
            value.is_empty()
                || value.as_bytes().contains(&0)
                || value
                    .to_str()
                    .is_some_and(|value| value.starts_with("file:") || value == ":memory:")
        }) {
            return Err(usage.to_owned());
        }
        match (action, arguments.len()) {
            (Some("create"), 4) => Ok(Self::Create {
                source: PathBuf::from(&arguments[2]),
                target: PathBuf::from(&arguments[3]),
            }),
            (Some("check"), 3) => Ok(Self::Check {
                source: PathBuf::from(&arguments[2]),
            }),
            (Some("restore"), 4) => Ok(Self::Restore {
                source: PathBuf::from(&arguments[2]),
                target: PathBuf::from(&arguments[3]),
            }),
            _ => Err(usage.to_owned()),
        }
    }
}

pub(crate) async fn run(command: Command) -> Result<(), String> {
    let message = spawn_blocking(move || match command {
        Command::Create { source, target } => create(&source, &target).map(|()| "backup complete"),
        Command::Check { source } => check(&source).map(|()| "backup verified"),
        Command::Restore { source, target } => restore(&source, &target)
            .map(|()| "restore complete; database.sqlite3 is ready; all previous devices are revoked; register new device IDs and rebuild sync baselines"),
    }).await.context("backup worker failed")??;
    println!("{message}");
    Ok(())
}
