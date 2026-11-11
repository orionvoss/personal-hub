use super::super::error::Context;
use crate::core::{storage, sync};
use rusqlite::Connection;

pub(in crate::core::backup) struct State {
    pub(in crate::core::backup) version: i32,
    pub(in crate::core::backup) generation: String,
    pub(in crate::core::backup) high: i64,
}

pub(super) fn no_violations(connection: &Connection, sql: &str) -> Result<(), String> {
    let count: i64 = connection
        .query_row(sql, [], |row| row.get(0))
        .context("cannot inspect backup business consistency")?;
    if count != 0 {
        return Err("backup business consistency check failed".to_owned());
    }
    Ok(())
}

pub(in crate::core::backup) fn database(connection: &Connection) -> Result<State, String> {
    let identity: i32 = connection
        .pragma_query_value(None, "application_id", |row| row.get(0))
        .context("cannot read snapshot application identity")?;
    let version: i32 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .context("cannot read snapshot schema version")?;
    if identity != storage::APPLICATION_ID {
        return Err("snapshot belongs to another application".to_owned());
    }
    if !(4..=storage::SCHEMA_VERSION).contains(&version) {
        return Err(format!(
            "unsupported snapshot schema version; supported versions are 4 through {}",
            storage::SCHEMA_VERSION,
        ));
    }
    storage::validate_schema(connection, version)
        .context("snapshot is missing required schema or history")?;
    if storage::schema_objects(connection).context("cannot inspect snapshot schema")?
        != storage::expected_schema(version).context("cannot construct supported schema")?
    {
        return Err("snapshot schema differs from the supported application schema".to_owned());
    }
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
            "SELECT coalesce(max(sequence), 0) FROM sync_changes",
            [],
            |row| row.get(0),
        )
        .context("cannot read snapshot high watermark")?;
    let (generation, from, backup, time, baseline): (String, Option<String>, Option<String>, Option<String>, i64) =
        connection.query_row(
            "SELECT generation, restored_from_generation, restored_from_backup, restored_at_utc, baseline_sequence FROM sync_history WHERE singleton=1",
            [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
        ).context("cannot read snapshot history")?;
    no_violations(connection, "SELECT abs(count(*) - 1) FROM sync_history")?;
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
    let device_progress = if version >= 22 {
        "SELECT count(*) FROM devices WHERE length(id) NOT BETWEEN 1 AND 64 OR id GLOB '*[^A-Za-z0-9_-]*'
         OR acknowledged_cursor > (SELECT coalesce(max(sequence), 0) FROM sync_changes)
         OR baseline_seen_cursor > (SELECT coalesce(max(sequence), 0) FROM sync_changes)
         OR (sync_scope='all' AND baseline_required=1 AND acknowledged_cursor>0 AND acknowledged_cursor>baseline_seen_cursor)"
    } else {
        "SELECT count(*) FROM devices WHERE length(id) NOT BETWEEN 1 AND 64 OR id GLOB '*[^A-Za-z0-9_-]*'
         OR acknowledged_cursor > (SELECT coalesce(max(sequence), 0) FROM sync_changes)
         OR baseline_seen_cursor > (SELECT coalesce(max(sequence), 0) FROM sync_changes)
         OR (baseline_required=1 AND acknowledged_cursor>0 AND acknowledged_cursor>baseline_seen_cursor)"
    };
    no_violations(connection, device_progress)?;
    for sql in [
        "SELECT count(*) FROM sync_records WHERE length(id) NOT BETWEEN 1 AND 64 OR id GLOB '*[^A-Za-z0-9_-]*'
         OR length(CAST(content AS BLOB))>8192",
        "SELECT count(*) FROM sync_changes WHERE sequence<=0 OR length(CAST(content AS BLOB))>8192",
        "SELECT count(*) FROM sync_records r LEFT JOIN sync_changes c
         ON c.record_id=r.id AND c.version=r.version
         WHERE c.sequence IS NULL OR c.deleted IS NOT r.deleted OR c.content IS NOT r.content
         OR r.version != (SELECT max(version) FROM sync_changes WHERE record_id=r.id)",
        "SELECT count(*) FROM (SELECT record_id FROM sync_changes WHERE record_id IS NOT NULL GROUP BY record_id
         HAVING min(version)!=1 OR max(version)!=count(*))",
        "SELECT count(*) FROM sync_changes c JOIN sync_records r ON r.id=c.record_id
         WHERE c.deleted=1 AND (c.version=1 OR c.version!=r.version)",
        "SELECT count(*) FROM sync_changes c WHERE c.version>1 AND c.sequence <=
         (SELECT p.sequence FROM sync_changes p WHERE p.record_id=c.record_id AND p.version=c.version-1)",
        "SELECT abs(coalesce(max(sequence), 0) - count(*)) FROM sync_changes",
        "SELECT abs(coalesce((SELECT seq FROM sqlite_sequence WHERE name='sync_changes'),0)
         - coalesce((SELECT max(sequence) FROM sync_changes),0))",
        "SELECT count(*) FROM sqlite_sequence WHERE name!='sync_changes'",
        "SELECT count(*) FROM (SELECT name FROM sqlite_sequence GROUP BY name HAVING count(*)!=1)",
    ] {
        no_violations(connection, sql)?;
    }
    if version >= 22 {
        super::clients::validate(connection)?;
    }
    super::records::validate(connection)?;
    if version >= 5 {
        super::todos::validate(connection, version)?;
    }
    if version >= 6 {
        super::events::validate(connection)?;
    }
    if version >= 7 {
        super::recurrence::validate(connection, version)?;
    }
    if version >= 11 {
        super::finance::validate(connection)?;
    }
    if version >= 15 {
        super::projects::validate(connection)?;
    }
    if version >= 18 {
        super::vault::validate(connection)?;
    }
    if version >= 20 {
        super::material::validate(connection)?;
    }
    if version >= 19 {
        super::mail::validate(connection)?;
    }
    if version >= 13 {
        super::access::validate(connection, version)?;
    }
    // Every committed change and its one success receipt belong to the same transaction.
    // Aggregate once. A correlated receipt scan for every historical change
    // was quadratic (measured by scripts/performance-baseline.sh). The domain
    // adapters above still validate every request, transition and response.
    let tables = [
        ("sync_requests", 4),
        ("todo_requests", 5),
        ("event_requests", 6),
        ("series_requests", 7),
        ("finance_requests", 11),
        ("project_requests", 15),
        ("todo_series_requests", 17),
        ("vault_requests", 18),
        ("mail_requests", 19),
        ("material_requests", 20),
    ];
    let mut selects = tables.iter().filter(|(_, since)| version >= *since).map(|(table, _)| {
        if *table=="finance_requests" && version>=12 {
            "SELECT json_extract(response_json,'$.sequence') AS sequence FROM finance_requests WHERE response_status=200 AND json_type(response_json,'$.changes') IS NULL UNION ALL SELECT json_extract(j.value,'$.sequence') AS sequence FROM finance_requests r,json_each(r.response_json,'$.changes') j WHERE r.response_status=200".to_owned()
        } else {format!("SELECT json_extract(response_json,'$.sequence') AS sequence FROM {table} WHERE response_status=200")}
    }
    ).collect::<Vec<_>>().join(" UNION ALL ");
    if version >= 19 {
        selects.push_str(" UNION ALL SELECT json_extract(j.value,'$.sequence') AS sequence FROM mail_effect_receipts r,json_each(r.response_json,'$.changes') j");
    }
    let receipts = format!(
        "WITH receipts AS ({selects})
        SELECT count(*) FROM (SELECT sequence FROM sync_changes EXCEPT
        SELECT sequence FROM receipts GROUP BY sequence HAVING count(*)=1)"
    );
    no_violations(connection, &receipts)?;
    Ok(State {
        version,
        generation,
        high,
    })
}
