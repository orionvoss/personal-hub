//! Account seek pages and derived balances, plus single aggregate reads.
use super::super::{
    model::*,
    rules::{self, Book},
    storage::{COLUMNS, SqlBook, row},
};
use super::{amount, high, page_size, reference};
use crate::core::http::{ApiError, Reply};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
pub(in crate::modules::finance) fn read(c: &Connection, id: &str) -> Result<Reply, ApiError> {
    if !crate::core::identity::valid_id(id) {
        return Err(ApiError::bad_request("invalid_finance_id"));
    }
    let s = SqlBook(c)
        .get(id)
        .map_err(|_| ApiError::internal())?
        .filter(|s| !s.deleted)
        .ok_or_else(|| ApiError::not_found("finance_not_found"))?;
    let mut balances = BTreeMap::new();
    if let Some(Data::Account { currencies, .. }) = &s.data {
        let today =
            rules::today(reference()["as_of"].as_str().unwrap()).map_err(ApiError::bad_request)?;
        for cfg in currencies {
            balances.insert(
                cfg.id.clone(),
                if cfg.start_date > today {
                    Value::Null
                } else {
                    amount(
                        rules::balance(
                            cfg,
                            &SqlBook(c).days(&cfg.id).map_err(|_| ApiError::internal())?,
                        )
                        .map_err(|_| ApiError::internal())?,
                    )
                },
            );
        }
    }
    Ok(Reply::ok(
        json!({"finance":s,"balances":balances,"reference_sequence":high(c)?}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::modules::finance) struct Accounts {
    #[serde(default)]
    after: String,
    #[serde(default = "page_size")]
    limit: usize,
}
pub(in crate::modules::finance) fn accounts(
    c: &Connection,
    q: Accounts,
) -> Result<Reply, ApiError> {
    if !(1..=100).contains(&q.limit)
        || (!q.after.is_empty() && !crate::core::identity::valid_id(&q.after))
    {
        return Err(ApiError::bad_request("invalid_finance_page"));
    }
    let reference = reference();
    let today = reference["today"].as_str().unwrap();
    let mut stmt=c.prepare(&format!("SELECT {COLUMNS} FROM finance_entries WHERE kind='account' AND deleted=0 AND id>?1 ORDER BY id LIMIT ?2"))?;
    let mut entries: Vec<_> = stmt
        .query_map((&q.after, q.limit as i64 + 1), row)?
        .collect::<rusqlite::Result<_>>()?;
    let more = entries.len() > q.limit;
    entries.truncate(q.limit);
    let mut balances = BTreeMap::new();
    let book = SqlBook(c);
    for s in &entries {
        if let Some(Data::Account { currencies, .. }) = &s.data {
            for cfg in currencies {
                let n = if cfg.start_date.as_str() > today {
                    Value::Null
                } else {
                    amount(
                        rules::balance(cfg, &book.days(&cfg.id).map_err(|_| ApiError::internal())?)
                            .map_err(|_| ApiError::internal())?,
                    )
                };
                balances.insert(cfg.id.clone(), n);
            }
        }
    }
    Ok(Reply::ok(
        json!({"accounts":entries,"balances":balances,"has_more":more,"next_after":entries.last().map(|s|&s.id),"reference":reference,"reference_sequence":high(c)?}),
    ))
}
