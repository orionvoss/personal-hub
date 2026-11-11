//! Shape and field invariants of the finite finance data kinds.
use super::{CURRENCIES, minute, month, text};
use crate::{
    core::identity::valid_id,
    modules::{finance::model::*, time::dates},
};
use std::collections::BTreeSet;
impl Data {
    pub(in crate::modules::finance) fn validate(&self) -> Result<(), &'static str> {
        match self {
            Self::BillPlan { plan } => plan.validate()?,
            Self::BillPeriod { period } => period.validate()?,
            Self::Account { name, currencies } => {
                if !text(name, 256)
                    || name.trim().is_empty()
                    || !(1..=8).contains(&currencies.len())
                {
                    return Err("invalid_finance_account");
                }
                let mut ids = BTreeSet::new();
                let mut codes = BTreeSet::new();
                for c in currencies {
                    if !valid_id(&c.id)
                        || !ids.insert(&c.id)
                        || !codes.insert(&c.currency)
                        || !CURRENCIES.contains(&c.currency.as_str())
                    {
                        return Err("invalid_finance_currency");
                    }
                    dates::date(&c.start_date)?;
                }
            }
            Self::Transaction { transaction: t } => {
                dates::date(&t.date)?;
                if !minute(&t.minute) || !text(&t.category, 256) || !text(&t.note, 8192) {
                    return Err("invalid_finance_transaction");
                }
                for l in [&t.from, &t.to].into_iter().flatten() {
                    if !valid_id(&l.endpoint) || l.amount.0 <= 0 {
                        return Err("invalid_finance_leg");
                    }
                }
                if !matches!(
                    (t.kind, t.from.is_some(), t.to.is_some()),
                    (Kind::Income, false, true)
                        | (Kind::Expense, true, false)
                        | (Kind::Transfer, true, true)
                        | (Kind::Adjustment, true, false)
                        | (Kind::Adjustment, false, true)
                ) {
                    return Err("invalid_finance_legs");
                }
                if t.from
                    .as_ref()
                    .zip(t.to.as_ref())
                    .is_some_and(|(a, b)| a.endpoint == b.endpoint)
                {
                    return Err("same_finance_endpoint");
                }
            }
            Self::Budget {
                month: m,
                currency,
                limit,
            } => {
                month(m)?;
                if !CURRENCIES.contains(&currency.as_str()) || limit.0 <= 0 {
                    return Err("invalid_finance_budget");
                }
            }
        }
        Ok(())
    }
}
