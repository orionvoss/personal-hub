//! One filter/aggregate implementation shared by transaction pages and month views.
use super::super::{
    model::*,
    money::Money,
    rules::{self, Book},
    storage::{COLUMNS, SqlBook, row},
};
use super::{amount, high, page_size, reference};
use crate::core::http::{ApiError, Reply};
use crate::modules::time::dates;
use rusqlite::{Connection, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::modules::finance) struct Filter {
    pub start_date: Option<String>,
    pub end_date: Option<String>,
    pub types: Option<String>,
    pub category: Option<String>,
    pub min_amount: Option<String>,
    pub max_amount: Option<String>,
    pub exact_amount: Option<String>,
    pub currency: Option<String>,
    pub note: Option<String>,
    pub account: Option<String>,
    #[serde(default)]
    pub offset: usize,
    #[serde(default = "page_size")]
    pub limit: usize,
    pub at_sequence: Option<i64>,
}
pub(in crate::modules::finance) struct Matches {
    pub items: Vec<Snapshot>,
    pub total: usize,
    pub daily: Value,
    pub totals: BTreeMap<String, (i128, i128, i128)>,
    pub categories: BTreeMap<(String, String, bool), i128>,
}
fn add(n: &mut i128, v: i128) -> Result<(), ApiError> {
    *n = n
        .checked_add(v)
        .ok_or_else(|| ApiError::bad_request("money_overflow"))?;
    Ok(())
}
fn parse(v: &Option<String>) -> Result<Option<i64>, ApiError> {
    v.as_deref()
        .map(Money::parse)
        .transpose()
        .map(|v| v.map(|v| v.0))
        .map_err(ApiError::bad_request)
}
pub(in crate::modules::finance) fn matching(
    c: &Connection,
    q: &Filter,
) -> Result<Matches, ApiError> {
    if !(1..=100).contains(&q.limit)
        || q.offset > 100_000
        || q.offset > 0 && q.at_sequence.is_none()
    {
        return Err(ApiError::bad_request("invalid_finance_page"));
    }
    if q.at_sequence.is_some_and(|h| high(c).is_ok_and(|n| n != h)) {
        return Err(ApiError::conflict("finance_refresh_required"));
    }
    for date in [&q.start_date, &q.end_date].into_iter().flatten() {
        dates::date(date).map_err(ApiError::bad_request)?;
    }
    if q.start_date
        .as_ref()
        .zip(q.end_date.as_ref())
        .is_some_and(|(a, b)| a > b)
    {
        return Err(ApiError::bad_request("invalid_finance_date_range"));
    }
    let types = q
        .types
        .as_deref()
        .unwrap_or("income,expense,transfer,adjustment");
    let mut seen = BTreeSet::new();
    if types != "none" {
        for t in types.split(',') {
            if !["income", "expense", "transfer", "adjustment"].contains(&t) || !seen.insert(t) {
                return Err(ApiError::bad_request("invalid_finance_types"));
            }
        }
    }
    let (income, expense) = (seen.contains("income"), seen.contains("expense"));
    if q.note
        .as_ref()
        .is_some_and(|s| s.len() > 256 || s.contains('\0'))
        || q.category
            .as_ref()
            .is_some_and(|s| s.len() > 256 || s.contains('\0'))
    {
        return Err(ApiError::bad_request("invalid_finance_filter"));
    }
    if q.account
        .as_ref()
        .is_some_and(|s| !crate::core::identity::valid_id(s))
    {
        return Err(ApiError::bad_request("invalid_finance_id"));
    }
    let mut lo = parse(&q.min_amount)?;
    let mut hi = parse(&q.max_amount)?;
    if let Some(n) = parse(&q.exact_amount)? {
        if lo.is_some() || hi.is_some() {
            return Err(ApiError::bad_request("invalid_finance_amount_range"));
        }
        lo = Some(n);
        hi = Some(n);
    }
    if lo.zip(hi).is_some_and(|(a, b)| a > b) {
        return Err(ApiError::bad_request("invalid_finance_amount_range"));
    }
    let currency = if lo.is_some() || hi.is_some() {
        let code = q
            .currency
            .as_deref()
            .ok_or_else(|| ApiError::bad_request("finance_amount_currency_required"))?;
        if !rules::CURRENCIES.contains(&code) {
            return Err(ApiError::bad_request("invalid_finance_currency"));
        }
        Some(code)
    } else {
        None
    };
    if types == "none" {
        return Ok(Matches {
            items: Vec::new(),
            total: 0,
            daily: json!([]),
            totals: BTreeMap::new(),
            categories: BTreeMap::new(),
        });
    }
    // Bound actual date candidates before note/amount filtering, even for zero matches.
    let candidates:i64=c.query_row("SELECT count(*) FROM (SELECT id FROM finance_entries INDEXED BY finance_dates WHERE kind='transaction' AND deleted=0 AND json_extract(data,'$.date')>=coalesce(?1,'0001-01-01') AND json_extract(data,'$.date')<=coalesce(?2,'9999-12-31') LIMIT 100001)",params![q.start_date,q.end_date],|r|r.get(0))?;
    if candidates > 100_000 {
        return Err(ApiError::bad_request("finance_query_limit"));
    }
    // Inclusive business dates: compare canonical YYYY-MM-DD directly. No UTC boundary conversion.
    let sql=format!("SELECT {COLUMNS} FROM finance_entries INDEXED BY finance_dates WHERE kind='transaction' AND deleted=0
 AND json_extract(data,'$.date')>=coalesce(?1,'0001-01-01') AND json_extract(data,'$.date')<=coalesce(?2,'9999-12-31')
 AND instr(','||?3||',',','||json_extract(data,'$.kind')||',')>0
 AND (?4 IS NULL OR json_extract(data,'$.category')=?4)
 AND (?5 IS NULL OR instr(lower(json_extract(data,'$.note')),lower(?5))>0)
 AND (?6 IS NULL OR EXISTS(SELECT 1 FROM finance_endpoints ep WHERE ep.account_id=?6 AND ep.id IN(json_extract(data,'$.from.endpoint'),json_extract(data,'$.to.endpoint'))))
 AND (?7 IS NULL OR EXISTS(SELECT 1 FROM finance_endpoints ep WHERE ep.currency=?7 AND
 ((ep.id=json_extract(data,'$.from.endpoint') AND (?8 IS NULL OR json_extract(data,'$.from.amount')>=?8) AND (?9 IS NULL OR json_extract(data,'$.from.amount')<=?9))
 OR(ep.id=json_extract(data,'$.to.endpoint') AND (?8 IS NULL OR json_extract(data,'$.to.amount')>=?8) AND (?9 IS NULL OR json_extract(data,'$.to.amount')<=?9)))))
 ORDER BY json_extract(data,'$.date') DESC,json_extract(data,'$.minute') DESC,id LIMIT 100001");
    let mut stmt = c.prepare(&sql)?;
    let rows = stmt.query_map(
        params![
            q.start_date,
            q.end_date,
            types,
            q.category,
            q.note,
            q.account,
            currency,
            lo,
            hi
        ],
        row,
    )?;
    let mut items = Vec::new();
    let mut total = 0;
    let mut daily: BTreeMap<String, BTreeMap<String, (i128, i128)>> = BTreeMap::new();
    let mut totals = BTreeMap::new();
    let mut categories = BTreeMap::new();
    let mut currency_cache: BTreeMap<String, String> = BTreeMap::new();
    for s in rows {
        let s = s?;
        total += 1;
        if total > 100_000 {
            return Err(ApiError::bad_request("finance_query_limit"));
        }
        let t = s.transaction().ok_or_else(ApiError::internal)?;
        if matches!(t.kind, Kind::Income | Kind::Expense) {
            let l = if t.kind == Kind::Income {
                t.to.as_ref()
            } else {
                t.from.as_ref()
            }
            .ok_or_else(ApiError::internal)?;
            let code = if let Some(code) = currency_cache.get(&l.endpoint) {
                code.clone()
            } else {
                let (_, code) = SqlBook(c)
                    .identity(&l.endpoint)
                    .map_err(|_| ApiError::internal())?
                    .ok_or_else(ApiError::internal)?;
                currency_cache.insert(l.endpoint.clone(), code.clone());
                code
            };
            let day = daily
                .entry(t.date.clone())
                .or_default()
                .entry(code.clone())
                .or_insert((0, 0));
            let all = totals.entry(code.clone()).or_insert((0, 0, 0));
            let n = i128::from(l.amount.0);
            if t.kind == Kind::Income {
                add(&mut day.0, n)?;
                add(&mut all.0, n)?;
            } else {
                add(&mut day.1, n)?;
                add(&mut all.1, n)?;
                if t.included_in_budget {
                    add(&mut all.2, n)?;
                }
            }
            add(
                categories
                    .entry((code, t.category.clone(), t.kind == Kind::Income))
                    .or_default(),
                n,
            )?;
        }
        if total > q.offset && items.len() < q.limit {
            items.push(s);
        }
    }
    let daily: Vec<_> = daily
        .into_iter()
        .rev()
        .map(|(date, codes)| {
            let codes: Vec<_> = codes
                .into_iter()
                .map(|(code, (a, b))| {
                    let mut v = json!({"currency":code});
                    if income {
                        v["income"] = amount(a);
                    }
                    if expense {
                        v["expense"] = amount(b);
                    }
                    v
                })
                .collect();
            json!({"date":date,"currencies":codes})
        })
        .collect();
    Ok(Matches {
        items,
        total,
        daily: json!(daily),
        totals,
        categories,
    })
}
pub(in crate::modules::finance) fn transactions(
    c: &Connection,
    q: Filter,
) -> Result<Reply, ApiError> {
    let m = matching(c, &q)?;
    let next = q.offset + m.items.len();
    Ok(Reply::ok(
        json!({"transactions":m.items,"total":m.total,"daily":m.daily,"has_more":next<m.total,"next_offset":next,
  "reference_sequence":high(c)?,"reference":reference()}),
    ))
}
pub(in crate::modules::finance) fn categories(c: &Connection) -> Result<Reply, ApiError> {
    let mut stmt=c.prepare("WITH RECURSIVE labels(category) AS (
 SELECT min(json_extract(data,'$.category')) FROM finance_entries INDEXED BY finance_categories WHERE kind='transaction' AND deleted=0
 UNION ALL SELECT (SELECT min(json_extract(data,'$.category')) FROM finance_entries INDEXED BY finance_categories WHERE kind='transaction' AND deleted=0 AND json_extract(data,'$.category')>labels.category) FROM labels WHERE category IS NOT NULL
 ) SELECT category FROM labels WHERE category IS NOT NULL LIMIT 1001")?;
    let list: Vec<String> = stmt
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if list.len() > 1000 {
        return Err(ApiError::bad_request("finance_category_limit"));
    }
    Ok(Reply::ok(json!({"categories":list})))
}
