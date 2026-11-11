use super::{
    error::Context,
    files::{backup_directory, output_path, publish, stage_in},
    manifest::{SNAPSHOT, random_id, utc_now},
    snapshot::{LOCK_TIMEOUT, immutable},
    validation,
    verify::verified_copy,
};
use crate::core::storage;
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use std::{fs::File, path::Path};

pub(super) fn restore(source: &Path, target: &Path) -> Result<(), String> {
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
        "UPDATE devices SET revoked=1, acknowledged_cursor=0, baseline_required=1, baseline_seen_cursor=-1,
         baseline_target=CASE WHEN sync_scope='all' THEN 0 ELSE ?1 END", [manifest.high_watermark],
    ).context("cannot invalidate restored device authorizations")?;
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
