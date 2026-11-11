//! Read-only book contract and exact posting/balance arithmetic.
use crate::modules::finance::model::*;
use std::collections::BTreeMap;
// A finance-only read interface shared by SQL commands and chronological restore validation.
pub(in crate::modules::finance) trait Book {
    fn get(&self, id: &str) -> Result<Option<Snapshot>, String>;
    fn endpoint(&self, id: &str) -> Result<Option<(Snapshot, Currency)>, String>;
    fn identity(&self, id: &str) -> Result<Option<(String, String)>, String>;
    fn days(&self, id: &str) -> Result<BTreeMap<String, i128>, String>;
    fn budget(&self, month: &str, currency: &str) -> Result<Option<String>, String>;
    fn has_postings(&self, id: &str) -> Result<bool, String> {
        Ok(!self.days(id)?.is_empty())
    }
    fn check(&self, c: &Currency, changes: &BTreeMap<String, i128>) -> Result<i128, &'static str> {
        let mut days = self.days(&c.id).map_err(|_| "finance_storage_error")?;
        for (day, delta) in changes {
            let n = days.entry(day.clone()).or_default();
            *n = n.checked_add(*delta).ok_or("money_overflow")?;
        }
        balance(c, &days)
    }
}
pub(in crate::modules::finance) fn postings(t: &TransactionData) -> Vec<(String, String, i128)> {
    let mut v = Vec::new();
    if let Some(l) = &t.from {
        v.push((l.endpoint.clone(), t.date.clone(), -i128::from(l.amount.0)));
    }
    if let Some(l) = &t.to {
        v.push((l.endpoint.clone(), t.date.clone(), i128::from(l.amount.0)));
    }
    v
}
pub(in crate::modules::finance) fn balance(
    c: &Currency,
    days: &BTreeMap<String, i128>,
) -> Result<i128, &'static str> {
    let mut n = i128::from(c.initial.0);
    for (date, delta) in days {
        if date < &c.start_date {
            return Err("before_finance_start");
        }
        n = n.checked_add(*delta).ok_or("money_overflow")?;
        if i64::try_from(n).is_err() {
            return Err("balance_overflow");
        }
    }
    Ok(n)
}
