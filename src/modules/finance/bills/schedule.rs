use super::super::rules;
use super::{Plan, Terms};
use crate::modules::time::dates;
use chrono::{Datelike, NaiveDate};
use sha2::{Digest, Sha256};
fn identity(tag: &str, id: &str, month: &str) -> String {
    Sha256::digest(format!("{tag}\0{id}\0{month}"))
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
pub(in crate::modules::finance) fn period_id(id: &str, month: &str) -> String {
    identity("bill-period-v1", id, month)
}
pub(in crate::modules::finance) fn transaction_id(id: &str, month: &str) -> String {
    identity("bill-transaction-v1", id, month)
}
pub(in crate::modules::finance) fn month_number(month: &str) -> Result<i32, &'static str> {
    rules::month(month)?;
    let d = dates::date(&format!("{month}-01"))?;
    Ok((d.year() - 1) * 12 + d.month0() as i32)
}
pub(in crate::modules::finance) fn month_string(n: i32) -> Option<String> {
    (0..9999 * 12)
        .contains(&n)
        .then(|| format!("{:04}-{:02}", n / 12 + 1, n % 12 + 1))
}
pub(in crate::modules::finance) fn due(month: &str, day: u32) -> Result<String, &'static str> {
    let d = dates::date(&format!("{month}-01"))?;
    if !(1..=31).contains(&day) {
        return Err("invalid_bill_day");
    }
    let date = (1..=day)
        .rev()
        .find_map(|n| NaiveDate::from_ymd_opt(d.year(), d.month(), n))
        .ok_or("invalid_bill_day")?;
    Ok(date.format("%Y-%m-%d").to_string())
}
pub(in crate::modules::finance) fn validate_end(
    month: &str,
    day: u32,
    end: Option<&str>,
) -> Result<(), &'static str> {
    if let Some(end) = end {
        dates::date(end)?;
        if end < due(month, day)?.as_str() {
            return Err("invalid_bill_end");
        }
    }
    Ok(())
}
impl Plan {
    pub(in crate::modules::finance) fn occurrence(&self, month: &str) -> Option<(String, Terms)> {
        let r = self
            .revisions
            .iter()
            .rev()
            .find(|r| r.from_month.as_str() <= month)?;
        let date = due(month, r.terms.day).ok()?;
        if r.end_date.as_ref().is_some_and(|end| date > *end)
            || self.ended_on.as_ref().is_some_and(|end| date > *end)
        {
            return None;
        }
        Some((date, r.terms.clone()))
    }
    // Jump at revision boundaries, never walk days from the origin.
    pub(in crate::modules::finance) fn next(&self, from: i32) -> Option<(i32, String, Terms)> {
        let mut n = from.max(month_number(&self.start_month).ok()?);
        loop {
            let month = month_string(n)?;
            if let Some((date, terms)) = self.occurrence(&month) {
                return Some((n, date, terms));
            }
            if let Some(end) = &self.ended_on
                && month.as_str() > &end[..7]
            {
                return None;
            }
            n = month_number(
                &self
                    .revisions
                    .iter()
                    .find(|r| r.from_month > month)?
                    .from_month,
            )
            .ok()?;
        }
    }
}
