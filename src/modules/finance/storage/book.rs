//! SQL implementation of the finite finance Book read interface.
use super::super::{model::*, rules::Book};
use super::codec::convert;
use rusqlite::{Connection, OptionalExtension, Row};
use serde_json::Value;
use std::collections::BTreeMap;
pub(in crate::modules::finance) struct SqlBook<'a>(pub &'a Connection);
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
pub(in crate::modules::finance) fn row(r: &Row<'_>) -> rusqlite::Result<Snapshot> {
    row_with_raw(r).map(|(snapshot, _)| snapshot)
}
pub(in crate::modules::finance) fn row_with_raw(
    r: &Row<'_>,
) -> rusqlite::Result<(Snapshot, Option<String>)> {
    let raw: Option<String> = r.get(4)?;
    let data = raw
        .as_deref()
        .map(|s| {
            let mut v: Value =
                serde_json::from_str(s).map_err(|_| rusqlite::Error::InvalidQuery)?;
            convert(&mut v, false)?;
            serde_json::from_value(v).map_err(|_| rusqlite::Error::InvalidQuery)
        })
        .transpose()?;
    Ok((
        Snapshot {
            id: r.get(0)?,
            kind: r.get(1)?,
            version: r.get(2)?,
            deleted: r.get(3)?,
            data,
            created_at: r.get(5)?,
            updated_at: r.get(6)?,
        },
        raw,
    ))
}
pub(in crate::modules::finance) const COLUMNS: &str =
    "id,kind,version,deleted,data,created_at,updated_at";
impl Book for SqlBook<'_> {
    fn has_postings(&self, id: &str) -> Result<bool, String> {
        self.0
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM finance_postings WHERE endpoint_id=?1)",
                [id],
                |r| r.get(0),
            )
            .map_err(err)
    }
    fn get(&self, id: &str) -> Result<Option<Snapshot>, String> {
        self.0
            .query_row(
                &format!("SELECT {COLUMNS} FROM finance_entries WHERE id=?1"),
                [id],
                row,
            )
            .optional()
            .map_err(err)
    }
    fn identity(&self, id: &str) -> Result<Option<(String, String)>, String> {
        self.0
            .query_row(
                "SELECT account_id,currency FROM finance_endpoints WHERE id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(err)
    }
    fn endpoint(&self, id: &str) -> Result<Option<(Snapshot, Currency)>, String> {
        let Some((account, _)) = self.identity(id)? else {
            return Ok(None);
        };
        let Some(s) = self.get(&account)? else {
            return Ok(None);
        };
        if let Some(Data::Account { currencies, .. }) = &s.data
            && let Some(c) = currencies.iter().find(|c| c.id == id)
        {
            return Ok(Some((s.clone(), c.clone())));
        }
        Ok(None)
    }
    fn days(&self, id: &str) -> Result<BTreeMap<String, i128>, String> {
        let mut days = BTreeMap::new();
        let mut stmt=self.0.prepare("SELECT date,delta FROM finance_postings WHERE endpoint_id=?1 ORDER BY date,transaction_id").map_err(err)?;
        for pair in stmt
            .query_map([id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
            .map_err(err)?
        {
            let (day, delta) = pair.map_err(err)?;
            let n = days.entry(day).or_insert(0_i128);
            *n = n.checked_add(i128::from(delta)).ok_or("money_overflow")?;
        }
        Ok(days)
    }
    fn budget(&self, month: &str, currency: &str) -> Result<Option<String>, String> {
        self.0.query_row("SELECT id FROM finance_entries WHERE kind='budget' AND deleted=0 AND json_extract(data,'$.month')=?1 AND json_extract(data,'$.currency')=?2",(month,currency),|r|r.get(0)).optional().map_err(err)
    }
}

#[cfg(test)]
mod tests;
