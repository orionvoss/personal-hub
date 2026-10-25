use super::{
    error::Context,
    files::{digest, new_file, open_regular, output_path, publish, stage_in},
    manifest::{APPLICATION, FORMAT, MANIFEST, Manifest, SNAPSHOT, random_id, utc_now},
    snapshot::{immutable, snapshot},
    validation,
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
