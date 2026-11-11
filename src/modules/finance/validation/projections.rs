//! Compare the final authority, permanent endpoint identities and posting projection.
use super::{error, replay::Replay};
use crate::modules::finance::{
    rules,
    storage::{self, COLUMNS},
};
use rusqlite::Connection;
use std::collections::BTreeMap;

pub(super) fn validate(c: &Connection, replay: &Replay) -> Result<(), String> {
    let mut actual = BTreeMap::new();
    let mut canonical = true;
    let mut stmt = c
        .prepare(&format!("SELECT {COLUMNS} FROM finance_entries"))
        .map_err(error)?;
    for entry in stmt.query_map([], storage::row_with_raw).map_err(error)? {
        let (s, raw) = entry.map_err(error)?;
        canonical &= raw
            == s.data
                .as_ref()
                .map(storage::storage_data)
                .transpose()
                .map_err(error)?;
        actual.insert(s.id.clone(), s);
    }
    if actual != replay.entries {
        return Err("finance current state differs from last history".into());
    }
    // Reject noncanonical raw integer encodings, even if a permissive parser could read them.
    if !canonical {
        return Err("noncanonical finance storage".into());
    }
    let mut identities = BTreeMap::new();
    let mut stmt = c
        .prepare("SELECT id,account_id,currency FROM finance_endpoints")
        .map_err(error)?;
    for v in stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                (r.get::<_, String>(1)?, r.get::<_, String>(2)?),
            ))
        })
        .map_err(error)?
    {
        let (k, v) = v.map_err(error)?;
        identities.insert(k, v);
    }
    if identities != replay.identities {
        return Err("finance endpoint registry differs from history".into());
    }
    let mut expected = BTreeMap::new();
    for s in replay.entries.values() {
        if let Some(t) = s.transaction() {
            for (id, date, delta) in rules::postings(t) {
                expected.insert((s.id.clone(), id), (date, delta));
            }
        }
    }
    let mut actual = BTreeMap::new();
    let mut stmt = c
        .prepare("SELECT transaction_id,endpoint_id,date,delta FROM finance_postings")
        .map_err(error)?;
    for v in stmt
        .query_map([], |r| {
            Ok((
                (r.get::<_, String>(0)?, r.get::<_, String>(1)?),
                (r.get::<_, String>(2)?, i128::from(r.get::<_, i64>(3)?)),
            ))
        })
        .map_err(error)?
    {
        let (k, v) = v.map_err(error)?;
        actual.insert(k, v);
    }
    if actual != expected {
        return Err("finance posting projection differs from authority".into());
    }
    Ok(())
}
