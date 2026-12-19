//! Exact schema/history validation plus explicit record and domain receipt adapters.
mod access;

#[cfg(test)]
pub(crate) use access::validate_clients;

use super::{BackupDomain, Context};
use crate::core::{
    identity::valid_id,
    storage::{self, no_violations},
    sync::{self, EntityAdapter, Operation, Push},
};
use rusqlite::Connection;
use serde_json::{Value, json};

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
    if !(24..=storage::SCHEMA_VERSION).contains(&version) {
        return Err(format!(
            "unsupported snapshot schema version; use schema {} or the matching old release",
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
        if version >= 26 {
            "SELECT count(*) FROM sqlite_sequence WHERE name NOT IN ('sync_changes','browser_entries')
             OR (name='browser_entries' AND (typeof(seq)!='integer' OR seq<coalesce((SELECT max(id) FROM browser_entries),0)))"
        } else {
            "SELECT count(*) FROM sqlite_sequence WHERE name!='sync_changes'"
        },
        "SELECT count(*) FROM (SELECT name FROM sqlite_sequence GROUP BY name HAVING count(*)!=1)",
    ] {
        no_violations(connection, sql)?;
    }
    if version >= 22 {
        access::validate_clients(connection, entities, domains)?;
    }
    validate_records(connection)?;
    for domain in domains {
        (domain.validate)(connection, version)?;
    }
    if version >= 13 {
        access::validate(connection, version, entities)?;
    }
    // Every committed change and its one success receipt belong to the same transaction.
    // Aggregate once. A correlated receipt scan for every historical change
    // was quadratic (measured by scripts/performance-baseline.sh). The domain
    // adapters above still validate every request, transition and response.
    let mut select_parts = Vec::new();
    for entity in entities {
        if version < entity.min_schema {
            continue;
        }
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

fn record_at(connection: &Connection, id: &str, version: i64) -> Result<Value, String> {
    connection.query_row(
        "SELECT record_id, version, deleted, content FROM sync_changes WHERE record_id=?1 AND version=?2",
        (id, version), |row| Ok(json!({
            "id": row.get::<_, String>(0)?, "version": row.get::<_, i64>(1)?,
            "deleted": row.get::<_, bool>(2)?, "content": row.get::<_, Option<String>>(3)?
        })),
    ).context("cached result does not match retained change history")
}

fn validate_records(connection: &Connection) -> Result<(), String> {
    let mut statement = connection.prepare(
        "SELECT device_id, request_id, request_json, response_status, response_json FROM sync_requests"
    ).context("cannot inspect idempotency history")?;
    let mut rows = statement
        .query([])
        .context("cannot read idempotency history")?;
    while let Some(row) = rows.next().context("cannot read idempotency row")? {
        let device: String = row.get(0).context("invalid cached device")?;
        let key: String = row.get(1).context("invalid cached request ID")?;
        let request_json: String = row.get(2).context("invalid cached request")?;
        let status: u16 = row.get(3).context("invalid cached status")?;
        let response_json: String = row.get(4).context("invalid cached result")?;
        let request: Push =
            serde_json::from_str(&request_json).context("invalid cached request format")?;
        let response: Value =
            serde_json::from_str(&response_json).context("invalid cached result format")?;
        if !valid_id(&device)
            || !valid_id(&key)
            || request.request_id != key
            || !valid_id(&request.record_id)
            || request.base_version < 0
            || matches!(&request.operation, Operation::Put { content } if content.len()>8192)
        {
            return Err("invalid idempotency request fields".to_owned());
        }
        if status == 200 {
            let sequence = response["sequence"]
                .as_i64()
                .filter(|sequence| *sequence > 0)
                .ok_or("invalid cached success sequence")?;
            let (id, version, source): (String, i64, String) = connection
                .query_row(
                    "SELECT record_id, version, device_id FROM sync_changes WHERE sequence=?1",
                    [sequence],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .context("cached success is missing its atomic change")?;
            let next = request
                .base_version
                .checked_add(1)
                .ok_or("invalid cached base version")?;
            let (deleted, content) = match &request.operation {
                Operation::Put { content } => (false, Some(content.as_str())),
                Operation::Delete {} => (true, None),
            };
            let expected =
                json!({"id": id, "version": version, "deleted": deleted, "content": content});
            if source != device
                || id != request.record_id
                || version != next
                || expected != record_at(connection, &id, version)?
                || response != json!({"record": expected, "sequence": sequence})
            {
                return Err("cached success, request and change history disagree".to_owned());
            }
        } else if status == 409 {
            let current = response
                .get("current")
                .ok_or("cached conflict is missing current record")?;
            let code = response["error"]
                .as_str()
                .ok_or("invalid cached conflict code")?;
            let valid_conflict = if current.is_null() {
                code == "version_conflict"
                    && (request.base_version != 0
                        || matches!(request.operation, Operation::Delete {}))
            } else {
                let version = current["version"]
                    .as_i64()
                    .filter(|version| *version > 0)
                    .ok_or("invalid cached conflict version")?;
                if current != &record_at(connection, &request.record_id, version)? {
                    return Err("cached conflict differs from retained history".to_owned());
                }
                match code {
                    "record_deleted" => current["deleted"] == true,
                    "version_conflict" => {
                        current["deleted"] == false && version != request.base_version
                    }
                    _ => false,
                }
            };
            if !valid_conflict || response != json!({"error": code, "current": current}) {
                return Err("cached conflict and request disagree".to_owned());
            }
        } else {
            return Err("unsupported cached response status".to_owned());
        }
    }
    Ok(())
}
