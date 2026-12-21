//! Exact schema/history validation plus domain receipt adapters.
mod access;

use super::{BackupDomain, Context};
use crate::core::{
    storage::{self, no_violations},
    sync::{self, EntityAdapter},
};
use rusqlite::Connection;

pub(in crate::core::backup) struct State {
    pub(in crate::core::backup) version: i32,
    pub(in crate::core::backup) generation: String,
    pub(in crate::core::backup) high: i64,
}

pub(in crate::core::backup) fn database(
    connection: &Connection,
    entities: &'static [&'static EntityAdapter],
    domains: &'static [&'static BackupDomain],
) -> Result<State, String> {
    let identity: i32 = connection
        .pragma_query_value(None, "application_id", |row| row.get(0))
        .context("cannot read snapshot application identity")?;
    let version: i32 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .context("cannot read snapshot schema version")?;
    if identity != storage::APPLICATION_ID {
        return Err("snapshot belongs to another application".to_owned());
    }
    if version != storage::SCHEMA_VERSION {
        return Err(format!(
            "unsupported snapshot schema version; use schema {} or the matching old release",
            storage::SCHEMA_VERSION,
        ));
    }
    storage::validate_schema(connection, version)
        .context("snapshot is missing required schema or history")?;
    let integrity: String = connection
        .query_row("PRAGMA integrity_check(1)", [], |row| row.get(0))
        .context("cannot check SQLite snapshot integrity")?;
    if integrity != "ok" {
        return Err("SQLite snapshot integrity check failed".to_owned());
    }
    if connection
        .prepare("PRAGMA foreign_key_check")
        .context("cannot check snapshot foreign keys")?
        .query([])
        .context("cannot read snapshot foreign keys")?
        .next()
        .context("cannot inspect snapshot foreign key result")?
        .is_some()
    {
        return Err("snapshot foreign key check failed".to_owned());
    }
    let high: i64 = connection
        .query_row(
            "SELECT coalesce(max(sequence), 0) FROM object_changes",
            [],
            |row| row.get(0),
        )
        .context("cannot read snapshot high watermark")?;
    let (generation, from, backup, time, baseline): (String, Option<String>, Option<String>, Option<String>, i64) =
        connection.query_row(
            "SELECT generation, restored_from_generation, restored_from_backup, restored_at_utc, restored_through FROM database_state WHERE singleton=1",
            [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
        ).context("cannot read snapshot history")?;
    no_violations(connection, "SELECT abs(count(*) - 1) FROM database_state")?;
    if !sync::valid_generation(&generation) || baseline < 0 || baseline > high {
        return Err("invalid snapshot history metadata".to_owned());
    }
    match (from, backup, time) {
        (None, None, None) if baseline == 0 => {}
        (Some(from), Some(backup), Some(time))
            if sync::valid_generation(&from)
                && from != generation
                && sync::valid_generation(&backup)
                && time.len() == 20
                && time.ends_with('Z') =>
        {
            let normalized: Option<String> = connection
                .query_row(
                    "SELECT strftime('%Y-%m-%dT%H:%M:%SZ', ?1)",
                    [&time],
                    |row| row.get(0),
                )
                .context("cannot validate restore timestamp")?;
            if normalized.as_deref() != Some(&time) {
                return Err("invalid restore timestamp".to_owned());
            }
        }
        _ => return Err("invalid snapshot restore provenance".to_owned()),
    }
    no_violations(
        connection,
        "SELECT count(*) FROM receipt_namespaces WHERE length(id) NOT BETWEEN 1 AND 64 OR id GLOB '*[^A-Za-z0-9_-]*'",
    )?;
    for sql in [
        "SELECT count(*) FROM object_changes WHERE sequence<=0",
        "SELECT abs(coalesce(max(sequence), 0) - count(*)) FROM object_changes",
        "SELECT abs(coalesce((SELECT seq FROM sqlite_sequence WHERE name='object_changes'),0)
         - coalesce((SELECT max(sequence) FROM object_changes),0))",
            "SELECT count(*) FROM sqlite_sequence WHERE name NOT IN ('object_changes','browser_entries')
             OR (name='browser_entries' AND (typeof(seq)!='integer' OR seq<coalesce((SELECT max(id) FROM browser_entries),0)))",
        "SELECT count(*) FROM (SELECT name FROM sqlite_sequence GROUP BY name HAVING count(*)!=1)",
    ] {
        no_violations(connection, sql)?;
    }

    for domain in domains {
        (domain.validate)(connection, version)?;
    }
    access::validate(connection)?;
    // Every committed change and its one success receipt belong to the same transaction.
    // Aggregate once. A correlated receipt scan for every historical change
    // was quadratic (measured by scripts/performance-baseline.sh). The domain
    // adapters above still validate every request, transition and response.
    let mut select_parts = Vec::new();
    for entity in entities {
        if let Some(custom) = entity.receipt_sequence_sql {
            for sql in custom(version) {
                select_parts.push((*sql).to_owned());
            }
        } else {
            select_parts.push(format!(
                "SELECT json_extract(response_json,'$.sequence') AS sequence FROM {} WHERE response_status=200",
                entity.request_table
            ));
        }
    }
    for domain in domains {
        for extra in (domain.extra_receipt_sequences)(version) {
            select_parts.push((*extra).to_owned());
        }
    }
    let selects = select_parts.join(" UNION ALL ");
    let receipts = format!(
        "WITH receipts AS ({selects})
        SELECT count(*) FROM (SELECT sequence FROM object_changes EXCEPT
        SELECT sequence FROM receipts GROUP BY sequence HAVING count(*)=1)"
    );
    no_violations(connection, &receipts)?;
    Ok(State {
        version,
        generation,
        high,
    })
}
