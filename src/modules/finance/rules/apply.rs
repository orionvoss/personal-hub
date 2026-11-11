//! Versioned account, transaction and budget changes against the current book.
use super::{Book, business_date, postings};
use crate::modules::finance::{model::*, money::Money};
use std::collections::BTreeMap;
fn sql<T>(r: Result<T, String>) -> Result<T, &'static str> {
    r.map_err(|_| "finance_storage_error")
}
fn endpoint(b: &impl Book, id: &str) -> Result<(Snapshot, Currency), &'static str> {
    sql(b.endpoint(id))?.ok_or("finance_endpoint_missing")
}
pub(in crate::modules::finance) fn apply(
    b: &impl Book,
    r: &Mutation,
    at: &str,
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
            business_date(date, at)?;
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
                business_date(&t.date, at)?;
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

pub(in crate::modules::finance) fn apply_command(
    b: &impl Book,
    r: &Mutation,
    at: &str,
) -> Result<Vec<Snapshot>, &'static str> {
    if r.operation.is_bill() {
        crate::modules::finance::bills::apply(b, r, at)
    } else {
        apply(b, r, at).map(|s| s.into_iter().collect())
    }
}
