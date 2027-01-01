use rusqlite::{Connection, Transaction};
use sha2::{Digest, Sha256};

pub(crate) fn checkpoint(db: &Connection) -> rusqlite::Result<i64> {
    if db.pragma_query_value(None, "user_version", |r| r.get::<_, i32>(0))? == 30 {
        return Ok(0);
    }
    db.query_row(
        "SELECT coalesce((SELECT through_sequence FROM history_checkpoint),0)",
        [],
        |r| r.get(0),
    )
}

// Seal retained rows, including tombstones, in their original sequence order.
pub(crate) fn digest(db: &Connection, floor: i64) -> rusqlite::Result<String> {
    let mut hash = Sha256::new();
    hash.update(floor.to_be_bytes());
    for sql in [
        "SELECT * FROM object_changes WHERE sequence<=?1 ORDER BY sequence",
        "SELECT * FROM expired_requests WHERE ?1>0 ORDER BY domain,receipt_namespace,request_id",
    ] {
        let mut stmt = db.prepare(sql)?;
        let width = stmt.column_count();
        let mut rows = stmt.query([floor])?;
        while let Some(row) = rows.next()? {
            for i in 0..width {
                use rusqlite::types::ValueRef;
                match row.get_ref(i)? {
                    ValueRef::Null => hash.update([0]),
                    ValueRef::Integer(v) => {
                        hash.update([1]);
                        hash.update(v.to_be_bytes());
                    }
                    ValueRef::Text(v) => {
                        hash.update([2]);
                        hash.update((v.len() as u64).to_be_bytes());
                        hash.update(v);
                    }
                    _ => return Err(rusqlite::Error::InvalidQuery),
                }
            }
        }
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

pub(crate) fn verify_checkpoint(db: &Connection, floor: i64) -> Result<i64, String> {
    if floor == 0 {
        if db
            .pragma_query_value(None, "user_version", |r| r.get::<_, i32>(0))
            .map_err(|e| e.to_string())?
            > 30
        {
            super::no_violations(db, "SELECT count(*) FROM expired_requests")?;
        }
        return Ok(0);
    }
    let (removed, expected): (i64, String) = db
        .query_row("SELECT removed,digest FROM history_checkpoint", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .map_err(|e| e.to_string())?;
    if digest(db, floor).map_err(|e| e.to_string())? != expected {
        return Err("retained baseline mismatch".into());
    }
    for kind in KINDS {
        super::no_violations(
            db,
            &format!(
                "SELECT count(*) FROM expired_requests JOIN {kind}_requests USING(receipt_namespace,request_id) WHERE domain='{kind}'"
            ),
        )?;
    }
    Ok(removed)
}

const KINDS: [&str; 8] = [
    "todo",
    "project",
    "todo_series",
    "event",
    "series",
    "finance",
    "material",
    "mail",
];

// A multi-object command cannot be cut in half.
pub(crate) fn boundary(tx: &Transaction<'_>, requested: i64) -> rusqlite::Result<i64> {
    tx.query_row("SELECT coalesce(min(reference_sequence),?1) FROM (
        SELECT reference_sequence FROM finance_requests WHERE response_status=200 AND reference_sequence<?1
         AND reference_sequence+json_array_length(response_json,'$.changes')>?1
        UNION ALL SELECT reference_sequence FROM mail_effect_receipts WHERE reference_sequence<?1
         AND reference_sequence+json_array_length(response_json,'$.changes')>?1
        UNION ALL SELECT reference_sequence FROM mail_requests WHERE response_status=200
         AND reference_sequence<?1 AND json_extract(response_json,'$.sequence')>?1)",[requested],|r|r.get(0))
}

pub(crate) fn prune(tx: &Transaction<'_>, floor: i64) -> rusqlite::Result<usize> {
    for kind in KINDS {
        // Calendar receipts predate reference_sequence. Retain conflicts whose
        // observed version is still newer than the checkpoint.
        let expired = if matches!(kind, "series" | "event") {
            format!(
                "(response_status=200 AND json_extract(response_json,'$.sequence')<=?1)
              OR (response_status=409 AND NOT EXISTS(SELECT 1 FROM object_changes
                WHERE {kind}_id=json_extract(response_json,'$.current.id')
                AND version=json_extract(response_json,'$.current.version') AND sequence>?1))"
            )
        } else {
            "reference_sequence<?1".into()
        };
        tx.execute(&format!("INSERT INTO expired_requests SELECT '{kind}',receipt_namespace,request_id FROM {kind}_requests WHERE {expired}"),[floor])?;
        tx.execute(
            &format!("DELETE FROM {kind}_requests WHERE {expired}"),
            [floor],
        )?;
    }
    tx.execute(
        "DELETE FROM mail_effect_receipts WHERE reference_sequence<?1",
        [floor],
    )?;
    // Preserve permanent finance endpoint identities.
    let n=tx.execute("DELETE FROM object_changes WHERE sequence<=?1
       AND NOT (entity_type='finance' AND finance_id IN (SELECT id FROM finance_entries WHERE kind='account'))
       AND sequence NOT IN (SELECT max(sequence) FROM object_changes WHERE sequence<=?1
         GROUP BY entity_type,coalesce(todo_id,event_id,series_id,finance_id,project_id,todo_series_id,mail_id,material_id))",[floor])?;
    tx.execute("DELETE FROM collected_files WHERE hash NOT IN (SELECT json_extract(material_data,'$.data.file.hash') FROM object_changes WHERE entity_type='material' AND json_extract(material_data,'$.data.file.hash') IS NOT NULL)",[])?;
    tx.execute("INSERT INTO history_checkpoint VALUES(1,?1,?2,?3) ON CONFLICT(singleton) DO UPDATE SET
       through_sequence=excluded.through_sequence,removed=removed+excluded.removed,digest=excluded.digest",
       (floor,n as i64,digest(tx,floor)?))?;
    Ok(n)
}
