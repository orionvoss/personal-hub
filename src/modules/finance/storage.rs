//! Finance persistence adapters; exact storage JSON codec and SQL Book read implementation.
use super::{
    Currency, Data, Snapshot,
    money::{self, Money},
    rules::Book,
};
use rusqlite::{Connection, OptionalExtension, Row};
use serde_json::Value;
use std::collections::BTreeMap;

// Storage JSON contains signed i64 units. Public snapshots use decimal strings.
pub(super) fn convert(v: &mut Value, store: bool) -> Result<(), rusqlite::Error> {
    match v {
        Value::Object(m) => {
            for (k, v) in m {
                if ["initial", "amount", "limit"].contains(&k.as_str()) {
                    *v = if store {
                        Value::from(
                            Money::parse(v.as_str().ok_or(rusqlite::Error::InvalidQuery)?)
                                .map_err(|_| rusqlite::Error::InvalidQuery)?
                                .0,
                        )
                    } else {
                        Value::from(money::exact(i128::from(
                            v.as_i64().ok_or(rusqlite::Error::InvalidQuery)?,
                        )))
                    };
                } else {
                    convert(v, store)?;
                }
            }
        }
        Value::Array(a) => {
            for v in a {
                convert(v, store)?;
            }
        }
        _ => {}
    }
    Ok(())
}
pub(super) fn storage_data(data: &Data) -> Result<String, rusqlite::Error> {
    let mut v = serde_json::to_value(data).map_err(|_| rusqlite::Error::InvalidQuery)?;
    convert(&mut v, true)?;
    serde_json::to_string(&v).map_err(|_| rusqlite::Error::InvalidQuery)
}
pub(super) fn encode_snapshot(s: &Snapshot) -> Result<String, rusqlite::Error> {
    let mut v = serde_json::to_value(s).map_err(|_| rusqlite::Error::InvalidQuery)?;
    convert(&mut v, true)?;
    serde_json::to_string(&v).map_err(|_| rusqlite::Error::InvalidQuery)
}
pub(crate) fn decode_snapshot(encoded: &str) -> Result<Snapshot, rusqlite::Error> {
    let mut v: Value = serde_json::from_str(encoded).map_err(|_| rusqlite::Error::InvalidQuery)?;
    convert(&mut v, false)?;
    serde_json::from_value(v).map_err(|_| rusqlite::Error::InvalidQuery)
}

pub(super) struct SqlBook<'a>(pub &'a Connection);
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
pub(super) fn row(r: &Row<'_>) -> rusqlite::Result<Snapshot> {
    row_with_raw(r).map(|(snapshot, _)| snapshot)
}
pub(super) fn row_with_raw(r: &Row<'_>) -> rusqlite::Result<(Snapshot, Option<String>)> {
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
pub(super) const COLUMNS: &str = "id,kind,version,deleted,data,created_at,updated_at";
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
mod tests {
    use super::super::{Mutation, Operation, rules};
    use super::*;

    #[test]
    fn finance_posting_exists_keeps_same_day_zero_net_account_referenced() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE finance_entries(id TEXT PRIMARY KEY,kind TEXT,version INTEGER,deleted INTEGER,data TEXT,created_at TEXT,updated_at TEXT);
             CREATE TABLE finance_postings(transaction_id TEXT,endpoint_id TEXT,date TEXT,delta INTEGER);
             CREATE INDEX finance_endpoint_dates ON finance_postings(endpoint_id,date,transaction_id);
             INSERT INTO finance_postings VALUES('income','cny','2026-01-01',1),('expense','cny','2026-01-01',-1);",
        ).unwrap();
        let data = Data::Account {
            name: "test".into(),
            currencies: vec![Currency {
                id: "cny".into(),
                currency: "CNY".into(),
                initial: Money(0),
                start_date: "2026-01-01".into(),
            }],
        };
        c.execute(
            "INSERT INTO finance_entries VALUES('account','account',1,0,?1,?2,?2)",
            [storage_data(&data).unwrap(), "2026-01-01T00:00:00Z".into()],
        )
        .unwrap();
        let book = SqlBook(&c);
        assert_eq!(book.days("cny").unwrap()["2026-01-01"], 0);
        assert!(book.has_postings("cny").unwrap());
        assert!(!book.has_postings("missing").unwrap());
        let request = Mutation {
            request_id: "delete".into(),
            id: "account".into(),
            base_version: 1,
            operation: Operation::Delete {},
        };
        assert_eq!(
            rules::apply(
                &book,
                &request,
                "2026-01-02T00:00:00Z",
                chrono_tz::Asia::Hong_Kong
            ),
            Err("finance_account_referenced")
        );
        c.execute("DELETE FROM finance_postings", []).unwrap();
        assert!(!book.has_postings("cny").unwrap());
        assert!(
            rules::apply(
                &book,
                &request,
                "2026-01-02T00:00:00Z",
                chrono_tz::Asia::Hong_Kong
            )
            .unwrap()
            .unwrap()
            .deleted
        );
    }
}
