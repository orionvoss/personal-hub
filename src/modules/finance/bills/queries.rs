use super::*;
use crate::core::http::{ApiError, Reply};
use crate::modules::finance::queries::{self as finance, COLUMNS, SqlBook};
use crate::{
    core::identity::valid_id,
    modules::{
        finance::{
            model::*,
            rules::{self as finance_rules, Book},
        },
        time::dates,
    },
};
use rusqlite::{Connection, params};
use serde::Deserialize;
use serde_json::{Value, json};

fn get(c: &Connection, id: &str) -> Result<Option<Snapshot>, ApiError> {
    SqlBook(c).get(id).map_err(|_| ApiError::internal())
}
fn projection(
    c: &Connection,
    plan: &Snapshot,
    month: &str,
    reference: &Value,
) -> Result<Value, ApiError> {
    let id = period_id(&plan.id, month);
    let stored = get(c, &id)?;
    let today = reference["today"].as_str().unwrap();
    let (date, terms, status, transaction, version, original_version) = if let Some(s) = &stored {
        let Some(Data::BillPeriod { period: p }) = &s.data else {
            return Err(ApiError::internal());
        };
        let (status, transaction) = match &p.handling {
            Handling::Skipped => ("skipped", None),
            Handling::Confirmed { transaction_id, .. } => {
                let tx = get(c, transaction_id)?.ok_or_else(ApiError::internal)?;
                (
                    if tx.deleted {
                        "transaction_deleted"
                    } else {
                        "confirmed"
                    },
                    Some(tx),
                )
            }
        };
        (
            p.due_date.clone(),
            p.terms.clone(),
            status,
            transaction,
            s.version,
            p.plan_version,
        )
    } else {
        let Some(Data::BillPlan { plan: p }) = &plan.data else {
            return Err(ApiError::not_found("bill_period_cancelled"));
        };
        let (date, terms) = p
            .occurrence(month)
            .ok_or_else(|| ApiError::not_found("bill_period_cancelled"))?;
        let status = if date.as_str() < today {
            "overdue"
        } else if date == today {
            "due"
        } else {
            "future"
        };
        (date, terms, status, None, 0, plan.version)
    };
    let endpoint = SqlBook(c)
        .endpoint(&terms.endpoint)
        .map_err(|_| ApiError::internal())?;
    let valid = endpoint
        .as_ref()
        .is_some_and(|(_, cfg)| cfg.currency == terms.currency && cfg.start_date.as_str() <= today);
    Ok(
        json!({"id":id,"plan_id":plan.id,"month":month,"due_date":date,"terms":terms,"status":status,
        "version":version,"plan_version":plan.version,"original_plan_version":original_version,"plan_deleted":plan.deleted,
        "finance":stored,"transaction":transaction,"default_endpoint_valid":valid,"default_account_version":endpoint.map(|(a,_)|a.version)}),
    )
}
pub(super) fn detail(c: &Connection, id: &str, month: &str) -> Result<Reply, ApiError> {
    if !valid_id(id) {
        return Err(ApiError::bad_request("invalid_finance_id"));
    }
    finance_rules::month(month).map_err(ApiError::bad_request)?;
    let plan = get(c, id)?
        .filter(|s| s.kind == "bill_plan")
        .ok_or_else(|| ApiError::not_found("bill_not_found"))?;
    let reference = finance::reference();
    Ok(Reply::ok(
        json!({"period":projection(c,&plan,month,&reference)?,"plan":plan,"reference":reference,"reference_sequence":finance::high(c)?}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Plans {
    #[serde(default)]
    after: String,
    #[serde(default = "limit")]
    limit: usize,
    #[serde(default)]
    include_deleted: bool,
    at_sequence: Option<i64>,
}
fn limit() -> usize {
    25
}
pub(super) fn plans(c: &Connection, q: Plans) -> Result<Reply, ApiError> {
    if !(1..=100).contains(&q.limit) || (!q.after.is_empty() && !valid_id(&q.after)) {
        return Err(ApiError::bad_request("invalid_finance_page"));
    }
    let high = finance::high(c)?;
    if (!q.after.is_empty() && q.at_sequence.is_none()) || q.at_sequence.is_some_and(|n| n != high)
    {
        return Err(ApiError::conflict("finance_refresh_required"));
    }
    let mut stmt=c.prepare(&format!("SELECT {COLUMNS} FROM finance_entries WHERE kind='bill_plan' AND (?1 OR deleted=0) AND id>?2 ORDER BY id LIMIT ?3"))?;
    let mut plans = stmt
        .query_map(
            (q.include_deleted, &q.after, q.limit as i64 + 1),
            finance::row,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let more = plans.len() > q.limit;
    plans.truncate(q.limit);
    Ok(Reply::ok(
        json!({"plans":plans,"has_more":more,"next_after":plans.last().map(|s|&s.id),"reference":finance::reference(),"reference_sequence":high}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Periods {
    #[serde(default = "pending")]
    status: String,
    plan_id: Option<String>,
    start_date: Option<String>,
    end_date: Option<String>,
    #[serde(default = "limit")]
    limit: usize,
    #[serde(default)]
    after_date: String,
    #[serde(default)]
    after_id: String,
    at_sequence: Option<i64>,
    at_today: Option<String>,
}
fn pending() -> String {
    "pending".into()
}
pub(super) fn periods(c: &Connection, q: Periods) -> Result<Reply, ApiError> {
    if !(1..=100).contains(&q.limit)
        || !["pending", "due", "overdue", "future", "processed"].contains(&q.status.as_str())
        || q.plan_id.as_ref().is_some_and(|id| !valid_id(id))
        || q.after_date.is_empty() != q.after_id.is_empty()
        || (!q.after_id.is_empty() && !valid_id(&q.after_id))
    {
        return Err(ApiError::bad_request("invalid_bill_query"));
    }
    for d in [
        q.start_date.as_ref(),
        q.end_date.as_ref(),
        q.at_today.as_ref(),
        (!q.after_date.is_empty()).then_some(&q.after_date),
    ]
    .into_iter()
    .flatten()
    {
        dates::date(d).map_err(ApiError::bad_request)?;
    }
    let reference = finance::reference();
    let today = reference["today"].as_str().unwrap();
    let high = finance::high(c)?;
    if (!q.after_id.is_empty() && (q.at_sequence.is_none() || q.at_today.is_none()))
        || q.at_sequence.is_some_and(|v| v != high)
        || q.at_today.as_ref().is_some_and(|v| v != today)
    {
        return Err(ApiError::conflict("finance_refresh_required"));
    }
    let mut start = q.start_date.clone().unwrap_or_else(|| "0001-01-01".into());
    let mut end = q.end_date.clone().unwrap_or_else(|| "9999-12-31".into());
    if start > end {
        return Err(ApiError::bad_request("invalid_finance_date_range"));
    }
    match q.status.as_str() {
        "pending" => end = end.min(today.into()),
        "due" => {
            start = start.max(today.into());
            end = end.min(today.into());
        }
        "overdue" => {
            end = end.min(
                dates::date(today)
                    .unwrap()
                    .pred_opt()
                    .map(|d| d.to_string())
                    .unwrap_or_default(),
            )
        }
        "future" => {
            start = start.max(
                dates::date(today)
                    .unwrap()
                    .succ_opt()
                    .map(|d| d.to_string())
                    .unwrap_or_else(|| "9999-12-32".into()),
            )
        }
        _ => {}
    }
    let mut result = Vec::new();
    let mut examined = 0usize;
    if start <= end && q.status == "processed" {
        let sql = format!(
            "SELECT {COLUMNS} FROM finance_entries INDEXED BY finance_period_dates WHERE kind='bill_period' AND json_extract(data,'$.due_date')>=?1 AND json_extract(data,'$.due_date')<=?2 AND (json_extract(data,'$.due_date'),id)>(?3,?4) AND (?5 IS NULL OR json_extract(data,'$.plan_id')=?5) ORDER BY json_extract(data,'$.due_date'),id LIMIT ?6"
        );
        let mut stmt = c.prepare(&sql)?;
        let saved = stmt
            .query_map(
                params![
                    start,
                    end,
                    q.after_date,
                    q.after_id,
                    q.plan_id,
                    q.limit as i64 + 1
                ],
                finance::row,
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for s in saved {
            let Some(Data::BillPeriod { period: p }) = &s.data else {
                return Err(ApiError::internal());
            };
            let plan = get(c, &p.plan_id)?.ok_or_else(ApiError::internal)?;
            result.push(projection(c, &plan, &p.month, &reference)?);
            examined += 1;
        }
    } else if start <= end {
        let plans = if let Some(id) = &q.plan_id {
            get(c, id)?
                .into_iter()
                .filter(|s| s.kind == "bill_plan" && !s.deleted)
                .collect::<Vec<_>>()
        } else {
            let mut stmt=c.prepare(&format!("SELECT {COLUMNS} FROM finance_entries WHERE kind='bill_plan' AND deleted=0 ORDER BY id LIMIT 1001"))?;
            stmt.query_map([], finance::row)?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        if plans.len() > 1000 {
            return Err(ApiError::bad_request("bill_query_limit"));
        }
        for s in plans {
            let Some(Data::BillPlan { plan }) = &s.data else {
                return Err(ApiError::internal());
            };
            let lower = start.as_str().max(q.after_date.as_str());
            let mut n = month_number(&lower[..7]).map_err(ApiError::bad_request)?;
            let mut found = 0;
            while let Some((month, date, _)) = plan.next(n) {
                if date > end {
                    break;
                }
                n = month + 1;
                examined += 1;
                if examined > 100000 {
                    return Err(ApiError::bad_request("bill_query_limit"));
                }
                let m = month_string(month).unwrap();
                let id = period_id(&s.id, &m);
                if date < start
                    || (date.as_str(), id.as_str()) <= (q.after_date.as_str(), q.after_id.as_str())
                    || get(c, &id)?.is_some()
                {
                    continue;
                }
                result.push(projection(c, &s, &m, &reference)?);
                found += 1;
                if found > q.limit {
                    break;
                }
            }
        }
        result.sort_by(|a, b| {
            (a["due_date"].as_str(), a["id"].as_str())
                .cmp(&(b["due_date"].as_str(), b["id"].as_str()))
        });
    }
    let more = result.len() > q.limit;
    result.truncate(q.limit);
    let next = result
        .last()
        .map(|p| json!({"after_date":p["due_date"],"after_id":p["id"]}));
    Ok(Reply::ok(
        json!({"periods":result,"has_more":more,"next":next,"reference":reference,"reference_sequence":high,"examined":examined,
        "bounds":{"start_date":start,"end_date":end},"status":q.status}),
    ))
}
