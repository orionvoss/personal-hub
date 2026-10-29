use super::super::{model::*, money::Money, rules};
use super::{due, transaction_id, validate_end};
use crate::{core::identity::valid_id, modules::time::dates};
use serde::{Deserialize, Serialize};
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
    pub handling: Handling,
}
impl Terms {
    pub(in crate::modules::finance) fn validate(&self) -> Result<(), &'static str> {
        if self.name.trim().is_empty()
            || self.name.len() > 256
            || self.name.contains('\0')
            || !(1..=31).contains(&self.day)
            || !matches!(self.kind, Kind::Income | Kind::Expense)
            || !rules::CURRENCIES.contains(&self.currency.as_str())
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
        rules::month(&self.start_month)?;
        if self.revisions.is_empty()
            || self.revisions.len() > 256
            || self.revisions[0].from_month != self.start_month
        {
            return Err("invalid_bill_revisions");
        }
        let mut previous = "";
        for r in &self.revisions {
            rules::month(&r.from_month)?;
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
        rules::month(&self.month)?;
        self.terms.validate()?;
        if due(&self.month, self.terms.day)? != self.due_date
            || dates::instant(&self.handled_at).map(dates::utc).as_ref() != Ok(&self.handled_at)
            || self.due_date > rules::today(&self.handled_at)?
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
            rules::business_date(&actual.date, &self.handled_at)?;
        }
        Ok(())
    }
}
