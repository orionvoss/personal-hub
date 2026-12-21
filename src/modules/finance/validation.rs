//! Chronological replay, bounded by current state rather than history copies.
use super::{
    Currency, Data, Mutation, Snapshot, bills, http, money,
    rules::{self, Book},
    storage::{self, COLUMNS},
};
use crate::core::{dates, identity::valid_id};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn error(e: impl std::fmt::Display) -> String {
    format!("invalid finance backup: {e}")
}

#[derive(Default)]
struct Replay {
    schema: i32,
    prefixes: BTreeMap<String, money::Prefix>,
    entries: BTreeMap<String, Snapshot>,
    identities: BTreeMap<String, (String, String)>,
    days: BTreeMap<String, BTreeMap<String, (i128, usize)>>,
    budgets: BTreeMap<(String, String), String>,
}
impl Book for Replay {
    fn has_postings(&self, id: &str) -> Result<bool, String> {
        Ok(self.days.get(id).is_some_and(|days| !days.is_empty()))
    }
    fn check(&self, c: &Currency, changes: &BTreeMap<String, i128>) -> Result<i128, &'static str> {
        if self
            .days
            .get(&c.id)
            .and_then(|d| d.first_key_value())
            .is_some_and(|(d, _)| d < &c.start_date)
        {
            return Err("before_finance_start");
        }
        let mut prefix = self.prefixes.get(&c.id).cloned().unwrap_or_default();
        for (day, delta) in changes {
            if day < &c.start_date {
                return Err("before_finance_start");
            }
            prefix = prefix.add(day, *delta)?;
        }
        prefix.balance(c.initial.0)
    }
    fn get(&self, id: &str) -> Result<Option<Snapshot>, String> {
        Ok(self.entries.get(id).cloned())
    }
    fn identity(&self, id: &str) -> Result<Option<(String, String)>, String> {
        Ok(self.identities.get(id).cloned())
    }
    fn endpoint(&self, id: &str) -> Result<Option<(Snapshot, Currency)>, String> {
        if let Some((account, _)) = self.identities.get(id)
            && let Some(s) = self.entries.get(account)
            && let Some(Data::Account { currencies, .. }) = &s.data
            && let Some(c) = currencies.iter().find(|c| c.id == id)
        {
            return Ok(Some((s.clone(), c.clone())));
        }
        Ok(None)
    }
    fn days(&self, id: &str) -> Result<BTreeMap<String, i128>, String> {
        Ok(self
            .days
            .get(id)
            .map(|d| d.iter().map(|(date, (n, _))| (date.clone(), *n)).collect())
            .unwrap_or_default())
    }
    fn budget(&self, month: &str, currency: &str) -> Result<Option<String>, String> {
        Ok(self.budgets.get(&(month.into(), currency.into())).cloned())
    }
}
impl Replay {
    fn advance(&mut self, s: Snapshot) -> Result<(), String> {
        if !valid_id(&s.id)
            || s.version <= 0
            || s.deleted != s.data.is_none()
            || ![
                "account",
                "transaction",
                "budget",
                "bill_plan",
                "bill_period",
            ]
            .contains(&s.kind.as_str())
            || (self.schema < 12 && s.kind.starts_with("bill_"))
            || s.data
                .as_ref()
                .is_some_and(|d| d.kind() != s.kind || d.validate().is_err())
            || dates::instant(&s.created_at).map(dates::utc).as_ref() != Ok(&s.created_at)
            || dates::instant(&s.updated_at).map(dates::utc).as_ref() != Ok(&s.updated_at)
        {
            return Err("invalid finance snapshot".into());
        }
        if let Some(Data::BillPeriod { period }) = &s.data {
            if s.id != bills::period_id(&period.plan_id, &period.month)
                || s.version != 1
                || period.handled_at != s.created_at
            {
                return Err("invalid bill period identity or transition".into());
            }
            if let bills::Handling::Confirmed {
                transaction_id,
                actual,
            } = &period.handling
                && self
                    .entries
                    .get(transaction_id)
                    .and_then(Snapshot::transaction)
                    != Some(actual)
            {
                return Err("bill confirmation missing its original transaction".into());
            }
        }
        if let Some(old) = self.entries.get(&s.id) {
            if old.deleted
                || old.version.checked_add(1) != Some(s.version)
                || old.kind != s.kind
                || old.created_at != s.created_at
            {
                return Err("invalid finance history transition".into());
            }
        } else if s.version != 1 || s.deleted || s.created_at != s.updated_at {
            return Err("invalid first finance history".into());
        }
        let old = self.entries.get(&s.id).cloned();
        for (t, sign) in [
            (old.as_ref().and_then(Snapshot::transaction), -1_i128),
            (s.transaction(), 1),
        ] {
            if let Some(t) = t {
                for (id, date, delta) in rules::postings(t) {
                    let root = self.prefixes.entry(id.clone()).or_default();
                    *root = root.add(&date, delta * sign).map_err(error)?;
                    let days = self.days.entry(id).or_default();
                    let pair = days.entry(date.clone()).or_default();
                    pair.0 = pair
                        .0
                        .checked_add(delta * sign)
                        .ok_or("finance replay overflow")?;
                    if sign > 0 {
                        pair.1 += 1;
                    } else {
                        pair.1 = pair.1.checked_sub(1).ok_or("invalid finance postings")?;
                    }
                    if pair.1 == 0 {
                        if pair.0 != 0 {
                            return Err("invalid finance posting removal".into());
                        }
                        days.remove(&date);
                    }
                }
            }
        }
        if let Some(Data::Account { currencies, .. }) = &s.data {
            for c in currencies {
                let identity = (s.id.clone(), c.currency.clone());
                if self
                    .identities
                    .get(&c.id)
                    .is_some_and(|old| old != &identity)
                {
                    return Err("finance endpoint identity changed".into());
                }
                self.identities.insert(c.id.clone(), identity);
            }
        }
        if let Some(Data::Budget {
            month, currency, ..
        }) = old.as_ref().and_then(|s| s.data.as_ref())
        {
            self.budgets.remove(&(month.clone(), currency.clone()));
        }
        if let Some(Data::Budget {
            month, currency, ..
        }) = &s.data
            && self
                .budgets
                .insert((month.clone(), currency.clone()), s.id.clone())
                .is_some()
        {
            return Err("duplicate finance budget".into());
        }
        self.entries.insert(s.id.clone(), s);
        Ok(())
    }
}

pub(crate) fn validate_backup(c: &Connection, schema: i32) -> Result<(), String> {
    if schema >= 11 {
        validate(c)?;
    }
    Ok(())
}

pub(crate) fn validate(c: &Connection) -> Result<(), String> {
    // Stored receipts use the global position at command time. A rejected command
    // can follow another module's change without producing a finance change.
    let high: i64 = c
        .query_row(
            "SELECT coalesce(max(sequence),0) FROM object_changes",
            [],
            |row| row.get(0),
        )
        .map_err(error)?;
    let schema: i32 = c
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .map_err(error)?;
    let mut replay = Replay {
        schema,
        ..Replay::default()
    };
    let mut history=c.prepare("SELECT sequence,finance_data FROM object_changes WHERE entity_type='finance' ORDER BY sequence").map_err(error)?;
    let mut rows = history.query([]).map_err(error)?;
    let mut next = rows
        .next()
        .map_err(error)?
        .map(|r| Ok::<_, rusqlite::Error>((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
        .transpose()
        .map_err(error)?;
    let zone_column = if schema >= 25 {
        "time_zone"
    } else {
        "'Asia/Hong_Kong'"
    };
    let mut receipts=c.prepare(&format!("SELECT receipt_namespace,request_id,request_json,response_status,response_json,reference_sequence,as_of,{zone_column} FROM finance_requests ORDER BY reference_sequence,receipt_namespace,request_id")).map_err(error)?;
    let mut receipts = receipts.query([]).map_err(error)?;
    while let Some(row) = receipts.next().map_err(error)? {
        let device: String = row.get(0).map_err(error)?;
        let key: String = row.get(1).map_err(error)?;
        let encoded: String = row.get(2).map_err(error)?;
        let status: u16 = row.get(3).map_err(error)?;
        let response: String = row.get(4).map_err(error)?;
        let reference: i64 = row.get(5).map_err(error)?;
        let at: String = row.get(6).map_err(error)?;
        if reference < 0
            || reference > high
            || !valid_id(&device)
            || dates::instant(&at).map(dates::utc).as_ref() != Ok(&at)
        {
            return Err("invalid finance receipt reference".into());
        }
        while next.as_ref().is_some_and(|(seq, _)| *seq <= reference) {
            let (_, data) = next.take().unwrap();
            let s = storage::decode_snapshot(&data).map_err(error)?;
            if storage::encode_snapshot(&s).map_err(error)? != data {
                return Err("noncanonical finance history".into());
            }
            replay.advance(s)?;
            next = rows
                .next()
                .map_err(error)?
                .map(|r| Ok::<_, rusqlite::Error>((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
                .transpose()
                .map_err(error)?;
        }
        let mut request: Mutation = serde_json::from_str(&encoded).map_err(error)?;
        request.normalize().map_err(error)?;
        if schema < 12 && request.operation.is_bill() {
            return Err("bill operation in an older schema".into());
        }
        if request.request_id != key || serde_json::to_string(&request).map_err(error)? != encoded {
            return Err("noncanonical finance request".into());
        }
        let response: Value = serde_json::from_str(&response).map_err(error)?;
        let zone = dates::zone(&row.get::<_, String>(7).map_err(error)?)?;
        let result = rules::apply_command(&replay, &request, &at, zone);
        let expected = match result {
            Ok(snapshots) => {
                if status != 200 {
                    return Err("finance success has conflict status".into());
                }
                let mut changes = Vec::new();
                for (index, s) in snapshots.into_iter().enumerate() {
                    let(seq,data,source,version,deleted,id):(i64,String,String,i64,bool,String)=c.query_row(
     "SELECT sequence,finance_data,receipt_namespace,version,deleted,finance_id FROM object_changes WHERE sequence=?1 AND entity_type='finance'",
     [reference+index as i64+1],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?))).map_err(error)?;
                    if source != device
                        || version != s.version
                        || deleted != s.deleted
                        || id != s.id
                        || data != storage::encode_snapshot(&s).map_err(error)?
                    {
                        return Err("finance receipt disagrees with history".into());
                    }
                    changes.push((seq, s));
                }
                http::success_body(&request, &changes, reference)
            }
            Err(code) => {
                if status != 409 || code == "finance_storage_error" {
                    return Err("invalid finance conflict".into());
                }
                json!({"error":code,"current":replay.get(&request.id)?,"reference_sequence":reference})
            }
        };
        if response != expected {
            return Err("finance request and receipt disagree".into());
        }
    }
    // All histories must have one success receipt (the core coverage pass enforces uniqueness).
    while let Some((_, data)) = next.take() {
        let s = storage::decode_snapshot(&data).map_err(error)?;
        if storage::encode_snapshot(&s).map_err(error)? != data {
            return Err("noncanonical finance history".into());
        }
        replay.advance(s)?;
        next = rows
            .next()
            .map_err(error)?
            .map(|r| Ok::<_, rusqlite::Error>((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .transpose()
            .map_err(error)?;
    }
    validate_projections(c, &replay)
}

// Compare the final authority, permanent endpoint identities and posting projection.
fn validate_projections(c: &Connection, replay: &Replay) -> Result<(), String> {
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
