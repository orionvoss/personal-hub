use super::{
    error::Context,
    files::{new_file, open_regular},
};
use rusqlite::{
    Connection, OpenFlags,
    backup::{Backup, StepResult},
};
use std::{
    fs::File,
    os::unix::ffi::OsStrExt,
    path::Path,
    thread,
    time::{Duration, Instant},
};
pub(super) const LOCK_TIMEOUT: Duration = Duration::from_secs(5);
const COPY_TIMEOUT: Duration = Duration::from_secs(30);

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
