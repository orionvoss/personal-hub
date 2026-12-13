//! Finance rules shared by transactional commands and chronological validation.
use super::{
    Currency, Data, Kind, Leg, Mutation, Operation, Snapshot, TransactionData, money::Money,
};
use crate::core::{dates, identity::valid_id};
use std::collections::{BTreeMap, BTreeSet};

pub(super) const CURRENCIES: [&str; 8] = ["CNY", "GBP", "USD", "EUR", "JPY", "HKD", "SGD", "AUD"];
pub(super) fn today(at: &str, zone: chrono_tz::Tz) -> Result<String, &'static str> {
    Ok(dates::instant(at)?
        .with_timezone(&zone)
        .format("%Y-%m-%d")
        .to_string())
}
fn text(s: &str, max: usize) -> bool {
    s.len() <= max && !s.contains('\0')
}
pub(super) fn business_date(s: &str, at: &str, zone: chrono_tz::Tz) -> Result<(), &'static str> {
    dates::date(s)?;
    if s > today(at, zone)?.as_str() {
        return Err("future_finance_date");
    }
    Ok(())
}
fn minute(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 5
        && b[2] == b':'
        && b.iter()
            .enumerate()
            .all(|(i, b)| i == 2 || b.is_ascii_digit())
        && (b[0] - b'0') * 10 + b[1] - b'0' < 24
        && (b[3] - b'0') * 10 + b[4] - b'0' < 60
}
pub(super) fn month(s: &str) -> Result<(), &'static str> {
    dates::date(&format!("{s}-01")).map(|_| ())
}

// Shape and field invariants of the finite finance data kinds.
impl Data {
    pub(super) fn validate(&self) -> Result<(), &'static str> {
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

// Canonical command inputs, including the explicit bill and adjustment commands.
impl Mutation {
    pub(super) fn normalize(&mut self) -> Result<(), &'static str> {
        if !valid_id(&self.request_id) || !valid_id(&self.id) || self.base_version < 0 {
            return Err("invalid_finance_mutation");
        }
        match &mut self.operation {
            Operation::CreateBill {
                start_month,
                terms,
                end_date,
            } => {
                month(start_month)?;
                terms.validate()?;
                super::bills::validate_end(start_month, terms.day, end_date.as_deref())?;
            }
            Operation::EditBill { terms, end_date } => {
                terms.validate()?;
                if let Some(d) = end_date {
                    dates::date(d)?;
                }
            }
            Operation::EndBill {} => {}
            Operation::SkipBill {
                plan_id,
                plan_version,
                month: m,
            }
            | Operation::ConfirmBill {
                plan_id,
                plan_version,
                month: m,
                ..
            } => {
                if !valid_id(plan_id)
                    || *plan_version <= 0
                    || self.id != super::bills::period_id(plan_id, m)
                {
                    return Err("invalid_bill_identity");
                }
                month(m)?;
                if let Operation::ConfirmBill {
                    account_version,
                    transaction,
                    ..
                } = &self.operation
                {
                    if *account_version <= 0 {
                        return Err("invalid_bill_confirmation");
                    }
                    Data::Transaction {
                        transaction: transaction.clone(),
                    }
                    .validate()?;
                }
            }
            Operation::Put { data } => {
                if matches!(data, Data::BillPlan { .. } | Data::BillPeriod { .. }) {
                    return Err("use_bill_commands");
                }
                data.validate()?;
                if let Data::Account { currencies, .. } = data {
                    currencies.sort_by(|a, b| a.id.cmp(&b.id));
                }
            }
            Operation::Delete {} => {}
            Operation::Adjust {
                endpoint,
                account_version,
                date,
                minute: m,
                note,
                ..
            } => {
                if !valid_id(endpoint) || *account_version <= 0 || !minute(m) || !text(note, 8192) {
                    return Err("invalid_finance_adjustment");
                }
                dates::date(date)?;
            }
        }
        Ok(())
    }
}

// Read-only book contract and exact posting/balance arithmetic.
// A finance-only read interface shared by SQL commands and chronological restore validation.
pub(super) trait Book {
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
pub(super) fn postings(t: &TransactionData) -> Vec<(String, String, i128)> {
    let mut v = Vec::new();
    if let Some(l) = &t.from {
        v.push((l.endpoint.clone(), t.date.clone(), -i128::from(l.amount.0)));
    }
    if let Some(l) = &t.to {
        v.push((l.endpoint.clone(), t.date.clone(), i128::from(l.amount.0)));
    }
    v
}
pub(super) fn balance(c: &Currency, days: &BTreeMap<String, i128>) -> Result<i128, &'static str> {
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

// Versioned account, transaction and budget changes against the current book.
fn sql<T>(r: Result<T, String>) -> Result<T, &'static str> {
    r.map_err(|_| "finance_storage_error")
}
fn endpoint(b: &impl Book, id: &str) -> Result<(Snapshot, Currency), &'static str> {
    sql(b.endpoint(id))?.ok_or("finance_endpoint_missing")
}
pub(super) fn apply(
    b: &impl Book,
    r: &Mutation,
    at: &str,
    zone: chrono_tz::Tz,
) -> Result<Option<Snapshot>, &'static str> {
    let current = sql(b.get(&r.id))?;
    if current.as_ref().is_some_and(|s| s.kind == "bill_period") {
        return Err("bill_period_immutable");
    }
    if current.as_ref().is_some_and(|s| s.deleted) {
        return Err("finance_deleted");
    }
    if current.as_ref().map_or(0, |s| s.version) != r.base_version {
        return Err("version_conflict");
    }
    let data = match &r.operation {
        Operation::CreateBill { .. }
        | Operation::EditBill { .. }
        | Operation::EndBill { .. }
        | Operation::SkipBill { .. }
        | Operation::ConfirmBill { .. } => return Err("use_bill_commands"),
        Operation::Put { data } => {
            if current.as_ref().is_some_and(|s| s.kind != data.kind()) {
                return Err("finance_kind_locked");
            }
            if let Data::Transaction { transaction: t } = data
                && (t.kind == Kind::Adjustment
                    || current
                        .as_ref()
                        .and_then(Snapshot::transaction)
                        .is_some_and(|t| t.kind == Kind::Adjustment))
            {
                return Err("use_finance_adjustment");
            }
            Some(data.clone())
        }
        Operation::Delete {} => {
            if current.is_none() {
                return Err("version_conflict");
            }
            None
        }
        Operation::Adjust {
            endpoint: id,
            account_version,
            expected_balance,
            target_balance,
            date,
            minute,
            note,
        } => {
            if current
                .as_ref()
                .is_some_and(|s| s.transaction().is_none_or(|t| t.kind != Kind::Adjustment))
            {
                return Err("finance_kind_locked");
            }
            let (a, c) = endpoint(b, id)?;
            let actual = b.check(&c, &BTreeMap::new())?;
            if a.version != *account_version || actual != i128::from(expected_balance.0) {
                return Err("stale_finance_balance");
            }
            business_date(date, at, zone)?;
            if date < &c.start_date {
                return Err("before_finance_start");
            }
            let old = current
                .as_ref()
                .and_then(Snapshot::transaction)
                .and_then(|t| {
                    postings(t)
                        .into_iter()
                        .find(|(endpoint, _, _)| endpoint == id)
                        .map(|(_, _, delta)| delta)
                })
                .unwrap_or(0);
            let delta = i128::from(target_balance.0)
                .checked_sub(actual)
                .and_then(|n| n.checked_add(old))
                .ok_or("money_overflow")?;
            if delta == 0 && current.is_none() {
                return Ok(None);
            }
            if delta == 0 {
                None
            } else {
                let leg = Some(Leg {
                    endpoint: id.clone(),
                    amount: Money(i64::try_from(delta.abs()).map_err(|_| "money_overflow")?),
                });
                Some(Data::Transaction {
                    transaction: TransactionData {
                        kind: Kind::Adjustment,
                        date: date.clone(),
                        minute: minute.clone(),
                        from: if delta < 0 { leg.clone() } else { None },
                        to: if delta > 0 { leg } else { None },
                        category: "漏记补记".into(),
                        note: note.clone(),
                        included_in_budget: false,
                    },
                })
            }
        }
    };
    if let Some(d) = &data {
        d.validate()?;
    }
    if let Some(Data::Account { currencies, .. }) = &data {
        for c in currencies {
            if sql(b.identity(&c.id))?.is_some_and(|(a, code)| a != r.id || code != c.currency) {
                return Err("finance_endpoint_identity");
            }
            b.check(c, &BTreeMap::new())?;
        }
    }
    if let Some(Data::Account { currencies, .. }) = current.as_ref().and_then(|s| s.data.as_ref()) {
        for c in currencies {
            let kept = matches!(&data,Some(Data::Account{currencies,..})if currencies.iter().any(|n|n.id==c.id));
            if !kept && sql(b.has_postings(&c.id))? {
                return Err("finance_account_referenced");
            }
        }
    }
    if let Some(Data::Budget {
        month, currency, ..
    }) = &data
        && sql(b.budget(month, currency))?.is_some_and(|id| id != r.id)
    {
        return Err("finance_budget_exists");
    }
    let mut deltas: BTreeMap<String, BTreeMap<String, i128>> = BTreeMap::new();
    for (t, sign) in [
        (current.as_ref().and_then(Snapshot::transaction), -1_i128),
        (
            data.as_ref().and_then(|d| {
                if let Data::Transaction { transaction } = d {
                    Some(transaction)
                } else {
                    None
                }
            }),
            1,
        ),
    ] {
        if let Some(t) = t {
            if sign == 1 {
                business_date(&t.date, at, zone)?;
                let mut codes = Vec::new();
                for l in [&t.from, &t.to].into_iter().flatten() {
                    let (_, c) = endpoint(b, &l.endpoint)?;
                    if t.date < c.start_date {
                        return Err("before_finance_start");
                    }
                    codes.push(c.currency);
                }
                if t.kind == Kind::Transfer
                    && codes[0] == codes[1]
                    && t.from.as_ref().unwrap().amount != t.to.as_ref().unwrap().amount
                {
                    return Err("unequal_finance_transfer");
                }
            }
            for (id, date, delta) in postings(t) {
                let n = deltas.entry(id).or_default().entry(date).or_default();
                *n = n.checked_add(delta * sign).ok_or("money_overflow")?;
            }
        }
    }
    for (id, changes) in deltas {
        let (_, c) = endpoint(b, &id)?;
        b.check(&c, &changes)?;
    }
    Ok(Some(Snapshot {
        id: r.id.clone(),
        kind: data
            .as_ref()
            .map(|d| d.kind().to_owned())
            .or_else(|| current.as_ref().map(|s| s.kind.clone()))
            .unwrap(),
        version: r.base_version.checked_add(1).ok_or("version_exhausted")?,
        deleted: data.is_none(),
        created_at: current
            .as_ref()
            .map(|s| s.created_at.clone())
            .unwrap_or_else(|| at.to_owned()),
        updated_at: at.to_owned(),
        data,
    }))
}

pub(super) fn apply_command(
    b: &impl Book,
    r: &Mutation,
    at: &str,
    zone: chrono_tz::Tz,
) -> Result<Vec<Snapshot>, &'static str> {
    if r.operation.is_bill() {
        super::bills::apply(b, r, at, zone)
    } else {
        apply(b, r, at, zone).map(|s| s.into_iter().collect())
    }
}
