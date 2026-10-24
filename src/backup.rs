//! Owner-only, local, full SQLite snapshots. All work runs on a blocking worker.
mod events;
mod todos;
mod validation;

use std::{
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::{
        ffi::OsStrExt,
        fs::{OpenOptionsExt, PermissionsExt},
    },
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use rusqlite::{
    Connection, OpenFlags, TransactionBehavior,
    backup::{Backup, StepResult},
};
use rustix::fs::{CWD, Mode, OFlags, RenameFlags, open, renameat_with};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tempfile::{Builder, TempDir};
use tokio::task::spawn_blocking;

use crate::{storage, sync};

const APPLICATION: &str = "personal-hub";
const FORMAT: u32 = 1;
const SNAPSHOT: &str = "database.sqlite3";
const MANIFEST: &str = "manifest.json";
const PENDING: &str = ".personal-hub-pending-";
const MANIFEST_LIMIT: u64 = 16 * 1024;
const LOCK_TIMEOUT: Duration = Duration::from_secs(5);
const COPY_TIMEOUT: Duration = Duration::from_secs(30);

pub enum Command {
    Create { source: PathBuf, target: PathBuf },
    Check { source: PathBuf },
    Restore { source: PathBuf, target: PathBuf },
}

impl Command {
    pub fn parse(arguments: Vec<OsString>) -> Result<Self, String> {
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

pub async fn run(command: Command) -> Result<(), String> {
    let message = spawn_blocking(move || match command {
        Command::Create { source, target } => create(&source, &target).map(|()| "backup complete"),
        Command::Check { source } => check(&source).map(|()| "backup verified"),
        Command::Restore { source, target } => restore(&source, &target)
            .map(|()| "restore complete; database.sqlite3 is ready; all previous devices are revoked; register new device IDs and rebuild sync baselines"),
    }).await.context("backup worker failed")??;
    println!("{message}");
    Ok(())
}

// Do not expose database values, malformed JSON contents or credential digests in errors.
trait Context<T> {
    fn context(self, message: &'static str) -> Result<T, String>;
}
impl<T, E> Context<T> for Result<T, E> {
    fn context(self, message: &'static str) -> Result<T, String> {
        self.map_err(|_| message.to_owned())
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    backup_format_version: u32,
    application: String,
    sqlite_application_id: i32,
    schema_version: i32,
    backup_id: String,
    created_at_utc: String,
    snapshot_bytes: u64,
    snapshot_sha256: String,
    sync_generation: String,
    high_watermark: i64,
}

fn random_id() -> Result<String, String> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).context("secure random source unavailable")?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn utc_now(connection: &Connection) -> Result<String, String> {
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

fn open_regular(path: &Path) -> Result<File, String> {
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

fn new_file(path: &Path) -> Result<File, String> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .context("cannot create private output file")
}

fn output_path(target: &Path) -> Result<PathBuf, String> {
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

fn stage_in(parent: &Path) -> Result<TempDir, String> {
    Builder::new()
        .prefix(PENDING)
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(parent)
        .context("cannot create private staging directory")
}

// The destination is never replaced, even if another process creates it after preflight.
// A successful rename exposes only complete files. A later fsync failure is reported
// explicitly; the fully prepared artifact may then exist and must be checked.
fn publish(stage: TempDir, target: &Path) -> Result<(), String> {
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

fn immutable(path: &Path) -> Result<Connection, String> {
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

fn digest(file: &mut File) -> Result<String, String> {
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

fn snapshot(source: &Path, target: &Path) -> Result<(), String> {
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

fn create(source: &Path, target: &Path) -> Result<(), String> {
    let target = output_path(target)?;
    let stage = stage_in(target.parent().ok_or("missing target parent")?)?;
    let path = stage.path().join(SNAPSHOT);
    snapshot(source, &path)?;
    let connection = immutable(&path)?;
    let state = validation::database(&connection)?;
    let manifest = Manifest {
        backup_format_version: FORMAT,
        application: APPLICATION.to_owned(),
        sqlite_application_id: storage::APPLICATION_ID,
        schema_version: state.version,
        backup_id: random_id()?,
        created_at_utc: utc_now(&connection)?,
        snapshot_bytes: fs::metadata(&path)
            .context("cannot inspect snapshot length")?
            .len(),
        snapshot_sha256: digest(&mut open_regular(&path)?)?,
        sync_generation: state.generation,
        high_watermark: state.high,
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
    validate_files(stage.path(), &manifest)?;
    publish(stage, &target)
}

fn backup_directory(source: &Path) -> Result<PathBuf, String> {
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

fn read_manifest(source: &Path) -> Result<Manifest, String> {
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
    if !(4..=storage::SCHEMA_VERSION).contains(&manifest.schema_version) {
        return Err(
            "unsupported backup schema version; supported versions are 4, 5 and 6".to_owned(),
        );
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

fn validate_files(directory: &Path, manifest: &Manifest) -> Result<(), String> {
    let path = directory.join(SNAPSHOT);
    let mut file = open_regular(&path)?;
    if file.metadata().context("cannot inspect snapshot")?.len() != manifest.snapshot_bytes {
        return Err("snapshot size differs from manifest".to_owned());
    }
    if digest(&mut file)? != manifest.snapshot_sha256 {
        return Err("snapshot checksum differs from manifest".to_owned());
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
    let state = validation::database(&connection)?;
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
fn verified_copy(source: &Path, stage: &Path) -> Result<Manifest, String> {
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
    validate_files(stage, &manifest)?;
    Ok(manifest)
}

fn check(source: &Path) -> Result<(), String> {
    let source = backup_directory(source)?;
    let stage = Builder::new()
        .prefix(PENDING)
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .context("cannot create private check directory")?;
    verified_copy(&source, stage.path())?;
    Ok(())
}

fn restore(source: &Path, target: &Path) -> Result<(), String> {
    let source = backup_directory(source)?;
    let target = output_path(target)?;
    if target.starts_with(&source) {
        return Err("restore target must be outside the source backup".to_owned());
    }
    let stage = stage_in(target.parent().ok_or("missing target parent")?)?;
    let manifest = verified_copy(&source, stage.path())?;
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
    storage::upgrade(&mut connection).context("cannot upgrade private restored database")?;
    let generation = random_id()?;
    let restored_at = utc_now(&connection)?;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .context("cannot begin restore safety transaction")?;
    transaction.execute(
        "UPDATE sync_history SET generation=?1, restored_from_generation=?2, restored_from_backup=?3,
         restored_at_utc=?4, baseline_sequence=?5 WHERE singleton=1",
        (&generation, &manifest.sync_generation, &manifest.backup_id, restored_at, manifest.high_watermark),
    ).context("cannot establish restored sync history")?;
    transaction.execute(
        "UPDATE devices SET revoked=1, acknowledged_cursor=0, baseline_required=1, baseline_seen_cursor=-1", [],
    ).context("cannot invalidate restored device authorizations")?;
    transaction
        .commit()
        .context("cannot commit restored safety state")?;
    connection
        .close()
        .map_err(|_| "cannot close restored database")?;
    let connection = immutable(&path)?;
    let state = validation::database(&connection)?;
    if state.generation != generation || state.high != manifest.high_watermark {
        return Err("restored history verification failed".to_owned());
    }
    connection
        .close()
        .map_err(|_| "cannot close restored verification")?;
    File::open(&path)
        .and_then(|file| file.sync_all())
        .context("cannot sync restored database")?;
    publish(stage, &target)
}

#[cfg(test)]
mod tests;
