use super::{error::Context, files::open_regular};
use crate::core::{storage, sync};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

pub(super) const APPLICATION: &str = "personal-hub";
pub(super) const FORMAT: u32 = 1;
pub(super) const SNAPSHOT: &str = "database.sqlite3";
pub(super) const MANIFEST: &str = "manifest.json";
pub(super) const MANIFEST_LIMIT: u64 = 16 * 1024;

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
    if !(4..=storage::SCHEMA_VERSION).contains(&manifest.schema_version) {
        return Err(
            "unsupported backup schema version; supported versions are 4, 5, 6, 7, 8, 9 and 10"
                .to_owned(),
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
