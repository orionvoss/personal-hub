use super::{
    error::Context,
    files::{digest, new_file, open_regular, output_path, publish, stage_in},
    manifest::{APPLICATION, FORMAT, MANIFEST, Manifest, SNAPSHOT, random_id, utc_now},
    snapshot::{immutable, snapshot},
    verify::validate_files,
};
use crate::core::storage;
use std::{fs, io::Write, path::Path};

pub(super) fn create(source: &Path, target: &Path) -> Result<(), String> {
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
    let sync_generation = connection
        .query_row(
            "SELECT generation FROM sync_history WHERE singleton=1",
            [],
            |row| row.get(0),
        )
        .context("cannot read candidate history identity")?;
    let high_watermark = connection
        .query_row(
            "SELECT coalesce(max(sequence),0) FROM sync_changes",
            [],
            |row| row.get(0),
        )
        .context("cannot read candidate high watermark")?;
    let manifest = Manifest {
        backup_format_version: FORMAT,
        application: APPLICATION.to_owned(),
        sqlite_application_id: storage::APPLICATION_ID,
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
    validate_files(stage.path(), &manifest)?;
    publish(stage, &target)
}
