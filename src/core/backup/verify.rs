use super::{
    error::Context,
    files::{PENDING, backup_directory, digest, new_file, open_regular},
    manifest::{Manifest, SNAPSHOT, read_manifest},
    snapshot::immutable,
    validation,
};
use std::{fs, io::Read, os::unix::fs::PermissionsExt, path::Path};
use tempfile::Builder;

pub(super) fn validate_files(directory: &Path, manifest: &Manifest) -> Result<(), String> {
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
pub(super) fn verified_copy(source: &Path, stage: &Path) -> Result<Manifest, String> {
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

pub(super) fn check(source: &Path) -> Result<(), String> {
    let source = backup_directory(source)?;
    let stage = Builder::new()
        .prefix(PENDING)
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .context("cannot create private check directory")?;
    verified_copy(&source, stage.path())?;
    Ok(())
}
