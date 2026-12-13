//! Monthly plan authority, stable identities, handling, and rules.
pub(super) mod http;
#[cfg(test)]
mod tests;

use super::{
    Data, Kind, Leg, Mutation, Operation, Snapshot, TransactionData,
    money::Money,
    rules::{self as finance_rules, Book},
};
use crate::core::{dates, identity::valid_id};
use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::modules::finance) struct Terms {
    pub name: String,
    pub day: u32,
    pub kind: Kind,
    pub currency: String,
    pub endpoint: String,
    pub amount: Money,
    pub category: String,
    pub note: String,
    pub included_in_budget: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::modules::finance) struct Revision {
    pub from_month: String,
    pub terms: Terms,
    pub end_date: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::modules::finance) struct Plan {
    pub start_month: String,
    pub revisions: Vec<Revision>,
    pub ended_on: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::modules::finance) enum Handling {
    Skipped,
    Confirmed {
        transaction_id: String,
        actual: TransactionData,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::modules::finance) struct Period {
    pub plan_id: String,
    pub month: String,
    pub due_date: String,
    pub plan_version: i64,
    pub terms: Terms,
    pub handled_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handled_zone: Option<String>,
    pub handling: Handling,
}
impl Terms {
    pub(in crate::modules::finance) fn validate(&self) -> Result<(), &'static str> {
        if self.name.trim().is_empty()
            || self.name.len() > 256
            || self.name.contains('\0')
            || !(1..=31).contains(&self.day)
            || !matches!(self.kind, Kind::Income | Kind::Expense)
            || !finance_rules::CURRENCIES.contains(&self.currency.as_str())
            || !valid_id(&self.endpoint)
            || self.amount.0 <= 0
        {
            return Err("invalid_bill_terms");
        }
        self.transaction("2000-01-01".into(), "00:00".into())
            .validate()
    }
    fn transaction(&self, date: String, minute: String) -> Data {
        let leg = Some(Leg {
            endpoint: self.endpoint.clone(),
            amount: self.amount,
        });
        Data::Transaction {
            transaction: TransactionData {
                kind: self.kind,
                date,
                minute,
                from: if self.kind == Kind::Expense {
                    leg.clone()
                } else {
                    None
                },
                to: if self.kind == Kind::Income { leg } else { None },
                category: self.category.clone(),
                note: self.note.clone(),
                included_in_budget: self.included_in_budget,
            },
        }
    }
}
impl Plan {
    pub(in crate::modules::finance) fn validate(&self) -> Result<(), &'static str> {
        finance_rules::month(&self.start_month)?;
        if self.revisions.is_empty()
            || self.revisions.len() > 256
            || self.revisions[0].from_month != self.start_month
        {
            return Err("invalid_bill_revisions");
        }
        let mut previous = "";
        for r in &self.revisions {
            finance_rules::month(&r.from_month)?;
            r.terms.validate()?;
            if r.from_month.as_str() <= previous {
                return Err("invalid_bill_revisions");
            }
            validate_end(&r.from_month, r.terms.day, r.end_date.as_deref())?;
            previous = &r.from_month;
        }
        if let Some(d) = &self.ended_on {
            dates::date(d)?;
        }
        if serde_json::to_vec(self)
            .map_err(|_| "invalid_bill_plan")?
            .len()
            > 256 * 1024
        {
            return Err("bill_plan_limit");
        }
        Ok(())
    }
}
impl Period {
    pub(in crate::modules::finance) fn validate(&self) -> Result<(), &'static str> {
        if !valid_id(&self.plan_id) || self.plan_version <= 0 {
            return Err("invalid_bill_identity");
        }
        finance_rules::month(&self.month)?;
        self.terms.validate()?;
        let zone = dates::zone(self.handled_zone.as_deref().unwrap_or("Asia/Hong_Kong"))?;
        if due(&self.month, self.terms.day)? != self.due_date
            || dates::instant(&self.handled_at).map(dates::utc).as_ref() != Ok(&self.handled_at)
            || self.due_date > finance_rules::today(&self.handled_at, zone)?
        {
            return Err("invalid_bill_period");
        }
        if let Handling::Confirmed {
            transaction_id: id,
            actual,
        } = &self.handling
        {
            if *id != transaction_id(&self.plan_id, &self.month) || actual.kind != self.terms.kind {
                return Err("invalid_bill_link");
            }
            Data::Transaction {
                transaction: actual.clone(),
            }
            .validate()?;
            finance_rules::business_date(&actual.date, &self.handled_at, zone)?;
        }
        Ok(())
    }
}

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
    finance_rules::month(month)?;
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

fn get(b: &impl Book, id: &str) -> Result<Option<Snapshot>, &'static str> {
    b.get(id).map_err(|_| "finance_storage_error")
}
fn snapshot(
    r: &Mutation,
    current: Option<&Snapshot>,
    data: Data,
    at: &str,
) -> Result<Snapshot, &'static str> {
    data.validate()?;
    Ok(Snapshot {
        id: r.id.clone(),
        kind: data.kind().into(),
        version: r.base_version.checked_add(1).ok_or("version_exhausted")?,
        deleted: false,
        created_at: current
            .map(|s| s.created_at.clone())
            .unwrap_or_else(|| at.into()),
        updated_at: at.into(),
        data: Some(data),
    })
}
fn check_terms(b: &impl Book, t: &Terms) -> Result<(), &'static str> {
    let (_, c) = b
        .endpoint(&t.endpoint)
        .map_err(|_| "finance_storage_error")?
        .ok_or("finance_endpoint_missing")?;
    if c.currency != t.currency {
        return Err("bill_currency_mismatch");
    }
    Ok(())
}
pub(in crate::modules::finance) fn apply(
    b: &impl Book,
    r: &Mutation,
    at: &str,
    zone: chrono_tz::Tz,
) -> Result<Vec<Snapshot>, &'static str> {
    let current = get(b, &r.id)?;
    if current.as_ref().is_some_and(|s| s.deleted) {
        return Err("finance_deleted");
    }
    if current.as_ref().map_or(0, |s| s.version) != r.base_version {
        return Err("version_conflict");
    }
    let today = finance_rules::today(at, zone)?;
    match &r.operation {
        Operation::CreateBill {
            start_month,
            terms,
            end_date,
        } => {
            if current.is_some() {
                return Err("finance_kind_locked");
            }
            check_terms(b, terms)?;
            let plan = Plan {
                start_month: start_month.clone(),
                revisions: vec![Revision {
                    from_month: start_month.clone(),
                    terms: terms.clone(),
                    end_date: end_date.clone(),
                }],
                ended_on: None,
            };
            Ok(vec![snapshot(r, None, Data::BillPlan { plan }, at)?])
        }
        Operation::EditBill { .. } | Operation::EndBill {} => {
            let s = current.as_ref().ok_or("version_conflict")?;
            let Some(Data::BillPlan { plan }) = &s.data else {
                return Err("finance_kind_locked");
            };
            let mut plan = plan.clone();
            if let Operation::EditBill { terms, end_date } = &r.operation {
                if plan.ended_on.is_some() {
                    return Err("bill_ended");
                }
                check_terms(b, terms)?;
                let next = month_number(&today[..7])?
                    .checked_add(1)
                    .ok_or("invalid_bill_month")?;
                let from = month_string(next.max(month_number(&plan.start_month)?))
                    .ok_or("invalid_bill_month")?;
                validate_end(&from, terms.day, end_date.as_deref())?;
                if plan
                    .revisions
                    .last()
                    .is_some_and(|rev| rev.from_month == from)
                {
                    plan.revisions.pop();
                }
                plan.revisions.push(Revision {
                    from_month: from,
                    terms: terms.clone(),
                    end_date: end_date.clone(),
                });
            } else {
                if plan.ended_on.is_some() {
                    return Ok(vec![]);
                }
                plan.ended_on = Some(today);
            }
            Ok(vec![snapshot(r, Some(s), Data::BillPlan { plan }, at)?])
        }
        Operation::SkipBill {
            plan_id,
            plan_version,
            month,
        }
        | Operation::ConfirmBill {
            plan_id,
            plan_version,
            month,
            ..
        } => {
            if current.is_some() {
                return Err("bill_already_processed");
            }
            let s = get(b, plan_id)?.ok_or("bill_not_found")?;
            if s.deleted {
                return Err("bill_deleted");
            }
            if s.version != *plan_version {
                return Err("bill_rule_conflict");
            }
            let Some(Data::BillPlan { plan }) = &s.data else {
                return Err("bill_not_found");
            };
            let (due_date, terms) = plan.occurrence(month).ok_or("bill_period_cancelled")?;
            if due_date > today {
                return Err("bill_not_due");
            }
            let mut changes = vec![];
            let handling = if let Operation::ConfirmBill {
                account_version,
                transaction: actual,
                ..
            } = &r.operation
            {
                if actual.kind != terms.kind {
                    return Err("invalid_bill_confirmation");
                }
                let leg = actual
                    .from
                    .as_ref()
                    .or(actual.to.as_ref())
                    .ok_or("invalid_bill_confirmation")?;
                let (account, c) = b
                    .endpoint(&leg.endpoint)
                    .map_err(|_| "finance_storage_error")?
                    .ok_or("finance_endpoint_missing")?;
                if account.version != *account_version {
                    return Err("bill_account_conflict");
                }
                if c.currency != terms.currency {
                    return Err("bill_currency_mismatch");
                }
                let id = transaction_id(plan_id, month);
                if get(b, &id)?.is_some() {
                    return Err("bill_transaction_identity_taken");
                }
                let tx = Mutation {
                    request_id: r.request_id.clone(),
                    id: id.clone(),
                    base_version: 0,
                    operation: Operation::Put {
                        data: Data::Transaction {
                            transaction: actual.clone(),
                        },
                    },
                };
                changes.push(
                    finance_rules::apply(b, &tx, at, zone)?.ok_or("invalid_bill_confirmation")?,
                );
                Handling::Confirmed {
                    transaction_id: id,
                    actual: actual.clone(),
                }
            } else {
                Handling::Skipped
            };
            changes.push(snapshot(
                r,
                None,
                Data::BillPeriod {
                    period: Box::new(Period {
                        plan_id: plan_id.clone(),
                        month: month.clone(),
                        due_date,
                        plan_version: *plan_version,
                        terms,
                        handled_at: at.into(),
                        // Omission is the original Hong Kong period format.
                        handled_zone: (zone != chrono_tz::Asia::Hong_Kong)
                            .then(|| zone.name().to_owned()),
                        handling,
                    }),
                },
                at,
            )?);
            Ok(changes)
        }
        _ => Err("use_bill_commands"),
    }
}
