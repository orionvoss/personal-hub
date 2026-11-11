//! In-memory book state advanced once in chronological history order.
use super::error;
use crate::{
    core::identity::valid_id,
    modules::{
        finance::{
            model::*,
            rules::{self, Book},
        },
        time::dates,
    },
};
use std::collections::BTreeMap;
#[derive(Default)]
pub(super) struct Replay {
    pub(super) schema: i32,
    pub(super) prefixes: BTreeMap<String, crate::modules::finance::balances::Prefix>,
    pub(super) entries: BTreeMap<String, Snapshot>,
    pub(super) identities: BTreeMap<String, (String, String)>,
    pub(super) days: BTreeMap<String, BTreeMap<String, (i128, usize)>>,
    pub(super) budgets: BTreeMap<(String, String), String>,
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
    pub(super) fn advance(&mut self, s: Snapshot) -> Result<(), String> {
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
            if s.id != crate::modules::finance::bills::period_id(&period.plan_id, &period.month)
                || s.version != 1
                || period.handled_at != s.created_at
            {
                return Err("invalid bill period identity or transition".into());
            }
            if let crate::modules::finance::bills::Handling::Confirmed {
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
