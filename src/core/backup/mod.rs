//! Owner-only backups: private snapshot, strict verification and safe new-path restore.
mod storage;
pub(crate) use storage::snapshot;
#[cfg(test)]
mod tests;
mod validation;
pub(crate) use validation::database as validate_history;

use crate::core::{
    storage::{self as db_storage, ErrorContext as Context},
    sync::EntityAdapter,
};
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use std::{
    ffi::OsString,
    fs::{self, File},
    io::{Read, Write},
    os::unix::ffi::OsStrExt,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};
use storage::{
    APPLICATION, FORMAT, LOCK_TIMEOUT, MANIFEST, Manifest, PENDING, SNAPSHOT, backup_directory,
    digest, immutable, new_file, open_regular, output_path, publish, random_id, read_manifest,
    stage_in, utc_now,
};
use tempfile::Builder;
use tokio::task::spawn_blocking;

pub(crate) struct BackupDomain {
    pub(crate) validate: fn(&Connection) -> Result<(), String>,
    pub(crate) extra_receipt_sequences: &'static [&'static str],
}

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

pub(crate) async fn run(
    command: Command,
    entities: &'static [&'static EntityAdapter],
    domains: &'static [&'static BackupDomain],
) -> Result<(), String> {
    let operation = match command {
        Command::Create { .. } => "create",
        Command::Check { .. } => "check",
        Command::Restore { .. } => "restore",
    };
    let message = spawn_blocking(move || match command {
        Command::Create { source, target } => {
            create(&source, &target, entities, domains).map(|()| "backup complete")
        }
        Command::Check { source } => check(&source, entities, domains).map(|()| "backup verified"),
        Command::Restore { source, target } => restore(&source, &target, entities, domains).map(
            |()| "restore complete; database.sqlite3 is ready; old sessions revoked; sign in again",
        ),
    })
    .await
    .context("backup worker failed")
    .and_then(|result| result)
    .inspect_err(|_| tracing::error!(component = "backup", operation, "backup command failed"))?;
    println!("{message}");
    Ok(())
}

fn create(
    source: &Path,
    target: &Path,
    entities: &'static [&'static EntityAdapter],
    domains: &'static [&'static BackupDomain],
) -> Result<(), String> {
    let target = output_path(target)?;
    let stage = stage_in(target.parent().ok_or("missing target parent")?)?;
    let path = stage.path().join(SNAPSHOT);
    snapshot(source, &path)?;
    let connection = immutable(&path)?;
    // These fields only describe the private candidate. The full schema,
    // history, receipts, checksum and manifest are validated together below,
    // before publication, just as they are during check/restore. Do not replay
    // the complete history twice merely to obtain three manifest fields.
    let schema_version = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .context("cannot read candidate schema version")?;
    if !(30..=db_storage::SCHEMA_VERSION).contains(&schema_version) {
        return Err(format!(
            "unsupported snapshot schema version {schema_version}"
        ));
    }
    let sync_generation = connection
        .query_row(
            "SELECT generation FROM database_state WHERE singleton=1",
            [],
            |row| row.get(0),
        )
        .context("cannot read candidate history identity")?;
    let high_watermark = connection
        .query_row(
            "SELECT coalesce(max(sequence),0) FROM object_changes",
            [],
            |row| row.get(0),
        )
        .context("cannot read candidate high watermark")?;
    let manifest = Manifest {
        backup_format_version: FORMAT,
        application: APPLICATION.to_owned(),
        sqlite_application_id: db_storage::APPLICATION_ID,
        schema_version,
        backup_id: random_id()?,
        created_at_utc: utc_now(&connection)?,
        snapshot_bytes: fs::metadata(&path)
            .context("cannot inspect snapshot length")?
            .len(),
        snapshot_sha256: digest(&mut open_regular(&path)?)?,
        sync_generation,
        high_watermark,
    };
    connection
        .close()
        .map_err(|_| "cannot close snapshot validation")?;
    let mut file = new_file(&stage.path().join(MANIFEST))?;
    file.write_all(&serde_json::to_vec_pretty(&manifest).context("cannot encode backup manifest")?)
        .and_then(|()| file.write_all(b"\n"))
        .and_then(|()| file.sync_all())
        .context("cannot persist backup manifest")?;
    drop(file);
    // Exercise the same validation used by check/restore before publishing.
    validate_files(stage.path(), &manifest, entities, domains)?;
    publish(stage, &target)
}

fn validate_files(
    directory: &Path,
    manifest: &Manifest,
    entities: &'static [&'static EntityAdapter],
    domains: &'static [&'static BackupDomain],
) -> Result<(), String> {
    let path = directory.join(SNAPSHOT);
    let file = open_regular(&path)?;
    if file.metadata().context("cannot inspect snapshot")?.len() != manifest.snapshot_bytes {
        return Err("snapshot size differs from manifest".to_owned());
    }
    let connection = immutable(&path)?;
    let time: Option<String> = connection
        .query_row(
            "SELECT strftime('%Y-%m-%dT%H:%M:%SZ', ?1)",
            [&manifest.created_at_utc],
            |row| row.get(0),
        )
        .context("cannot validate creation time")?;
    if time.as_deref() != Some(&manifest.created_at_utc) {
        return Err("invalid UTC creation time".to_owned());
    }
    let actual: i32 = connection
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .context("cannot read schema version")?;
    if actual != manifest.schema_version {
        return Err("manifest schema mismatch".into());
    }
    let state = validation::database(&connection, entities, domains)?;
    if state.version != manifest.schema_version
        || state.generation != manifest.sync_generation
        || state.high != manifest.high_watermark
    {
        return Err("manifest and snapshot history disagree".to_owned());
    }
    connection
        .close()
        .map_err(|_| "cannot close read-only snapshot check")?;
    Ok(())
}

// The exact private bytes verified here are also the bytes prepared by restore.
// A concurrently changed original cannot be substituted after this verification.
fn verified_copy(
    source: &Path,
    stage: &Path,
    entities: &'static [&'static EntityAdapter],
    domains: &'static [&'static BackupDomain],
) -> Result<Manifest, String> {
    let manifest = read_manifest(source)?;
    let input = open_regular(&source.join(SNAPSHOT))?;
    if input
        .metadata()
        .context("cannot inspect backup snapshot")?
        .len()
        != manifest.snapshot_bytes
    {
        return Err("snapshot size differs from manifest".to_owned());
    }
    let mut output = new_file(&stage.join(SNAPSHOT))?;
    let count = std::io::copy(
        &mut input.take(
            manifest
                .snapshot_bytes
                .checked_add(1)
                .ok_or("invalid snapshot length")?,
        ),
        &mut output,
    )
    .context("cannot copy backup snapshot into private staging; artifact not published")?;
    if count != manifest.snapshot_bytes {
        return Err("backup snapshot changed while reading".to_owned());
    }
    output
        .sync_all()
        .context("cannot sync private snapshot copy")?;
    drop(output);
    if digest(&mut open_regular(&stage.join(SNAPSHOT))?)? != manifest.snapshot_sha256 {
        return Err("snapshot checksum differs from manifest".to_owned());
    }
    validate_files(stage, &manifest, entities, domains)?;
    Ok(manifest)
}

fn check(
    source: &Path,
    entities: &'static [&'static EntityAdapter],
    domains: &'static [&'static BackupDomain],
) -> Result<(), String> {
    let source = backup_directory(source)?;
    let stage = Builder::new()
        .prefix(PENDING)
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .context("cannot create private check directory")?;
    verified_copy(&source, stage.path(), entities, domains)?;
    Ok(())
}

fn restore(
    source: &Path,
    target: &Path,
    entities: &'static [&'static EntityAdapter],
    domains: &'static [&'static BackupDomain],
) -> Result<(), String> {
    let source = backup_directory(source)?;
    let target = output_path(target)?;
    if target.starts_with(&source) {
        return Err("restore target must be outside the source backup".to_owned());
    }
    let stage = stage_in(target.parent().ok_or("missing target parent")?)?;
    let manifest = verified_copy(&source, stage.path(), entities, domains)?;
    let path = stage.path().join(SNAPSHOT);
    let mut connection = Connection::open_with_flags(
        &path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .context("cannot prepare restored database")?;
    connection
        .busy_timeout(LOCK_TIMEOUT)
        .context("cannot bound restore lock wait")?;
    connection
        .pragma_update(None, "foreign_keys", true)
        .context("cannot enable restore foreign keys")?;
    connection
        .pragma_update(None, "synchronous", "FULL")
        .context("cannot configure restore durability")?;
    // Only this verified private restore copy may be upgraded; never the backup.
    db_storage::upgrade(&mut connection).context("cannot upgrade private restored database")?;
    let generation = random_id()?;
    let restored_at = utc_now(&connection)?;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .context("cannot begin restore safety transaction")?;
    transaction.execute(
        "UPDATE database_state SET generation=?1, restored_from_generation=?2, restored_from_backup=?3,
         restored_at_utc=?4, restored_through=?5 WHERE singleton=1",
        (&generation, &manifest.sync_generation, &manifest.backup_id, restored_at, manifest.high_watermark),
    ).context("cannot establish restored sync history")?;
    transaction
        .execute("DELETE FROM browser_entries", [])
        .context("cannot invalidate restored entries")?;
    transaction
        .execute("UPDATE owner_sessions SET revoked=1", [])
        .context("cannot invalidate restored sessions")?;
    transaction
        .commit()
        .context("cannot commit restored safety state")?;
    connection
        .close()
        .map_err(|_| "cannot close restored database")?;
    let connection = immutable(&path)?;
    // The private copy already passed full replay. Only restore metadata and
    // access state changed after that check.
    let valid: bool = connection
        .query_row(
            "SELECT generation=?1 AND restored_from_generation=?2
        AND restored_from_backup=?3 AND restored_through=?4
        AND NOT EXISTS(SELECT 1 FROM owner_sessions WHERE revoked=0)
        AND NOT EXISTS(SELECT 1 FROM browser_entries) FROM database_state WHERE singleton=1",
            (
                &generation,
                &manifest.sync_generation,
                &manifest.backup_id,
                manifest.high_watermark,
            ),
            |r| r.get(0),
        )
        .context("cannot verify restored state")?;
    if !valid {
        return Err("restored history verification failed".into());
    }
    connection
        .close()
        .map_err(|_| "cannot close restored verification")?;
    File::open(&path)
        .and_then(|file| file.sync_all())
        .context("cannot sync restored database")?;
    publish(stage, &target)
}
