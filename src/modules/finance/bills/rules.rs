use super::super::{
    model::*,
    rules::{self as finance_rules, Book},
};
use super::validate_end;
use super::{
    Handling, Period, Plan, Terms, model::Revision, month_number, month_string, transaction_id,
};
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
) -> Result<Vec<Snapshot>, &'static str> {
    let current = get(b, &r.id)?;
    if current.as_ref().is_some_and(|s| s.deleted) {
        return Err("finance_deleted");
    }
    if current.as_ref().map_or(0, |s| s.version) != r.base_version {
        return Err("version_conflict");
    }
    let today = finance_rules::today(at)?;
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
                changes.push(finance_rules::apply(b, &tx, at)?.ok_or("invalid_bill_confirmation")?);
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
