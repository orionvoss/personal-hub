//! Backup private files, manifest parsing, and SQLite consistent snapshot copies.
use super::Context;
use crate::core::{storage, sync};
use rusqlite::{
    Connection, OpenFlags,
    backup::{Backup, StepResult},
};
use rustix::fs::{CWD, Mode, OFlags, RenameFlags, open, renameat_with};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::Read,
    os::unix::{
        ffi::OsStrExt,
        fs::{OpenOptionsExt, PermissionsExt},
    },
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tempfile::{Builder, TempDir};

pub(super) const PENDING: &str = ".personal-hub-pending-";
pub(super) const APPLICATION: &str = "personal-hub";
pub(super) const FORMAT: u32 = 1;
pub(super) const SNAPSHOT: &str = "database.sqlite3";
pub(super) const MANIFEST: &str = "manifest.json";
const MANIFEST_LIMIT: u64 = 16 * 1024;

pub(super) const LOCK_TIMEOUT: Duration = Duration::from_secs(5);
const COPY_TIMEOUT: Duration = Duration::from_secs(30);

pub(super) fn open_regular(path: &Path) -> Result<File, String> {
    let fd = open(
        path,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
        Mode::empty(),
    )
    .context("required file is missing, unreadable or a symbolic link")?;
    let file = File::from(fd);
    if !file
        .metadata()
        .context("cannot inspect required file")?
        .is_file()
    {
        return Err("required path is not a regular file".to_owned());
    }
    Ok(file)
}

pub(super) fn new_file(path: &Path) -> Result<File, String> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .context("cannot create private output file")
}

pub(super) fn output_path(target: &Path) -> Result<PathBuf, String> {
    let bytes = target.as_os_str().as_bytes();
    if bytes == b"." || bytes == b".." || bytes.ends_with(b"/.") || bytes.ends_with(b"/..") {
        return Err("target must have an explicit new directory name".to_owned());
    }
    let name = target
        .file_name()
        .filter(|name| !name.as_bytes().starts_with(PENDING.as_bytes()))
        .ok_or("target must name a new directory, not a pending artifact")?;
    if target.as_os_str().as_bytes().ends_with(b"/") {
        return Err("target must name a new directory without a trailing slash".to_owned());
    }
    let parent = target
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = fs::canonicalize(parent).context("target parent must already exist")?;
    if !parent.is_dir() {
        return Err("target parent is not a directory".to_owned());
    }
    let path = parent.join(name);
    match fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(path),
        _ => Err("target already exists or cannot be inspected; refusing overwrite".to_owned()),
    }
}

pub(super) fn stage_in(parent: &Path) -> Result<TempDir, String> {
    Builder::new()
        .prefix(PENDING)
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(parent)
        .context("cannot create private staging directory")
}

// The destination is never replaced, even if another process creates it after preflight.
// A successful rename exposes only complete files. A later fsync failure is reported
// explicitly; the fully prepared artifact may then exist and must be checked.
pub(super) fn publish(stage: TempDir, target: &Path) -> Result<(), String> {
    File::open(stage.path())
        .and_then(|file| file.sync_all())
        .context("cannot sync prepared directory; artifact not published")?;
    let parent = File::open(target.parent().ok_or("missing target parent")?)
        .context("cannot open target parent")?;
    parent
        .sync_all()
        .context("cannot sync target parent; artifact not published")?;
    renameat_with(CWD, stage.path(), CWD, target, RenameFlags::NOREPLACE)
        .context("cannot publish artifact without replacing a target; artifact not published")?;
    // The TempDir's old name no longer exists; it must never own/delete the final name.
    let _ = stage.keep();
    parent.sync_all().context("complete artifact published but parent sync failed; verify the explicit target before retrying")
}

pub(super) fn digest(file: &mut File) -> Result<String, String> {
    let mut hash = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let count = file
            .read(&mut buffer)
            .context("cannot read snapshot for checksum")?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    Ok(hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

pub(super) fn backup_directory(source: &Path) -> Result<PathBuf, String> {
    let metadata = fs::symlink_metadata(source).context("backup directory is missing")?;
    if !metadata.is_dir()
        || metadata.file_type().is_symlink()
        || source
            .file_name()
            .is_some_and(|name| name.as_bytes().starts_with(PENDING.as_bytes()))
    {
        return Err(
            "backup must be a published regular directory, not a link or pending artifact"
                .to_owned(),
        );
    }
    let source = fs::canonicalize(source).context("cannot resolve backup directory")?;
    if source
        .file_name()
        .is_some_and(|name| name.as_bytes().starts_with(PENDING.as_bytes()))
    {
        return Err("pending directories are not published backups".to_owned());
    }
    let mut entries: Vec<_> = fs::read_dir(&source)
        .context("cannot read backup directory")?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect::<Result<_, _>>()
        .context("cannot enumerate backup files")?;
    entries.sort();
    if entries != [OsString::from(SNAPSHOT), OsString::from(MANIFEST)] {
        return Err("backup must contain exactly database.sqlite3 and manifest.json; side files are not supported".to_owned());
    }
    Ok(source)
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Manifest {
    pub(super) backup_format_version: u32,
    pub(super) application: String,
    pub(super) sqlite_application_id: i32,
    pub(super) schema_version: i32,
    pub(super) backup_id: String,
    pub(super) created_at_utc: String,
    pub(super) snapshot_bytes: u64,
    pub(super) snapshot_sha256: String,
    pub(super) sync_generation: String,
    pub(super) high_watermark: i64,
}

use serde::{Deserialize, Serialize};

pub(super) fn random_id() -> Result<String, String> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).context("secure random source unavailable")?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub(super) fn utc_now(connection: &Connection) -> Result<String, String> {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("system clock predates Unix epoch")?
        .as_secs();
    connection
        .query_row(
            "SELECT strftime('%Y-%m-%dT%H:%M:%SZ', ?1, 'unixepoch')",
            [i64::try_from(seconds).context("system clock exceeds supported range")?],
            |row| row.get(0),
        )
        .context("cannot format UTC creation time")
}

pub(super) fn read_manifest(source: &Path) -> Result<Manifest, String> {
    let mut bytes = Vec::new();
    open_regular(&source.join(MANIFEST))?
        .take(MANIFEST_LIMIT + 1)
        .read_to_end(&mut bytes)
        .context("cannot read backup manifest")?;
    if bytes.len() as u64 > MANIFEST_LIMIT {
        return Err("backup manifest is too large".to_owned());
    }
    let manifest: Manifest =
        serde_json::from_slice(&bytes).context("invalid backup manifest JSON or fields")?;
    if manifest.backup_format_version != FORMAT {
        return Err("unsupported backup format version".to_owned());
    }
    if manifest.application != APPLICATION
        || manifest.sqlite_application_id != storage::APPLICATION_ID
    {
        return Err("backup belongs to another application".to_owned());
    }
    if !(24..=storage::SCHEMA_VERSION).contains(&manifest.schema_version) {
        return Err("unsupported backup schema version".to_owned());
    }
    if !sync::valid_generation(&manifest.backup_id)
        || !sync::valid_generation(&manifest.sync_generation)
        || !sync::valid_generation(&manifest.snapshot_sha256)
        || manifest.snapshot_bytes < 512
        || manifest.high_watermark < 0
        || manifest.created_at_utc.len() != 20
        || !manifest.created_at_utc.ends_with('Z')
    {
        return Err("invalid backup manifest field values".to_owned());
    }
    Ok(manifest)
}

pub(super) fn immutable(path: &Path) -> Result<Connection, String> {
    // Percent-encode every path byte, so ?, #, % and non-Unicode names cannot become URI options.
    let encoded: String = path
        .as_os_str()
        .as_bytes()
        .iter()
        .map(|byte| format!("%{byte:02X}"))
        .collect();
    let connection = Connection::open_with_flags(
        format!("file:{encoded}?immutable=1"),
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .context("cannot open snapshot read-only")?;
    connection
        .pragma_update(None, "trusted_schema", false)
        .context("cannot disable trusted schema")?;
    Ok(connection)
}

pub(super) fn snapshot(source: &Path, target: &Path) -> Result<(), String> {
    // Verify existence/type without CREATE; no migration, mode change or repair on source.
    let _file = open_regular(source)?;
    let source = Connection::open_with_flags(
        source,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .context("cannot open existing source database read-only")?;
    source
        .busy_timeout(LOCK_TIMEOUT)
        .context("cannot bound snapshot lock wait")?;
    let transaction = source
        .unchecked_transaction()
        .context("cannot begin snapshot read transaction")?;
    // The first read pins a single committed snapshot, not necessarily command start.
    transaction
        .query_row("SELECT count(*) FROM sqlite_schema", [], |row| {
            row.get::<_, i64>(0)
        })
        .context("cannot acquire snapshot read lock (5 second timeout) or source is not SQLite")?;
    new_file(target)?;
    let mut destination = Connection::open_with_flags(
        target,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .context("cannot open private snapshot destination")?;
    destination
        .busy_timeout(Duration::from_millis(100))
        .context("cannot bound destination lock wait")?;
    let deadline = Instant::now() + COPY_TIMEOUT;
    let busy_deadline = Instant::now() + LOCK_TIMEOUT;
    {
        let backup = Backup::new(&transaction, &mut destination)
            .context("cannot initialize SQLite Backup API")?;
        loop {
            if Instant::now() >= deadline {
                return Err("snapshot copy exceeded 30 second limit".to_owned());
            }
            match backup
                .step(128)
                .context("SQLite snapshot copy failed; artifact not published")?
            {
                StepResult::Done => break,
                StepResult::More => {}
                StepResult::Busy | StepResult::Locked => {
                    if Instant::now() >= busy_deadline {
                        return Err("snapshot lock retry exceeded 5 second limit".to_owned());
                    }
                    thread::sleep(Duration::from_millis(25));
                }
                _ => return Err("unsupported SQLite backup result".to_owned()),
            }
        }
    }
    transaction
        .rollback()
        .context("cannot release source snapshot")?;
    source.close().map_err(|_| "cannot close source snapshot")?;
    // Only the private output is normalized to a self-contained DELETE-mode database.
    let mode: String = destination
        .query_row("PRAGMA journal_mode=DELETE", [], |row| row.get(0))
        .context("cannot make snapshot self-contained")?;
    if mode != "delete" {
        return Err("snapshot is not self-contained".to_owned());
    }
    destination
        .close()
        .map_err(|_| "cannot close completed snapshot")?;
    File::open(target)
        .and_then(|file| file.sync_all())
        .context("cannot sync snapshot file")
}
