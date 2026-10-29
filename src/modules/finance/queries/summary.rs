//! Monthly income/expense/category totals and budget composition.
use super::super::{
    model::*,
    rules::{self, Book},
    storage::SqlBook,
};
use super::{
    amount, high, reference,
    transactions::{Filter, matching},
};
use crate::core::http::{ApiError, Reply};
use crate::modules::time::dates;
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::json;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::modules::finance) struct Month {
    pub month: String,
}
pub(in crate::modules::finance) fn summary(c: &Connection, q: Month) -> Result<Reply, ApiError> {
    rules::month(&q.month).map_err(ApiError::bad_request)?;
    let start = format!("{}-01", q.month);
    let day = dates::date(&start).map_err(ApiError::bad_request)?;
    use chrono::{Datelike, Months};
    let last = day
        .checked_add_months(Months::new(1))
        .and_then(|d| d.pred_opt())
        .ok_or_else(|| ApiError::bad_request("invalid_date"))?;
    if last.year() > 9999 {
        return Err(ApiError::bad_request("invalid_date"));
    }
    let m = matching(
        c,
        &Filter {
            start_date: Some(start),
            end_date: Some(last.to_string()),
            limit: 1,
            ..Filter::default()
        },
    )?;
    let mut codes = Vec::new();
    let book = SqlBook(c);
    for code in rules::CURRENCIES {
        let (a, b, used) = m.totals.get(code).copied().unwrap_or_default();
        let budget = book
            .budget(&q.month, code)
            .map_err(|_| ApiError::internal())?
            .map(|id| book.get(&id))
            .transpose()
            .map_err(|_| ApiError::internal())?
            .flatten();
        let remaining = match budget.as_ref().and_then(|s| s.data.as_ref()) {
            Some(Data::Budget { limit, .. }) => Some(amount(i128::from(limit.0) - used)),
            _ => None,
        };
        codes.push(json!({"currency":code,"income":amount(a),"expense":amount(b),"net":amount(a-b),"budget_used":amount(used),"budget":budget,"remaining":remaining}));
    }
    let categories:Vec<_>=m.categories.into_iter().map(|((currency,category,income),n)|json!({"currency":currency,"category":category,"kind":if income{"income"}else{"expense"},"amount":amount(n)})).collect();
    Ok(Reply::ok(
        json!({"month":q.month,"currencies":codes,"categories":categories,"reference_sequence":high(c)?,"reference":reference()}),
    ))
}
