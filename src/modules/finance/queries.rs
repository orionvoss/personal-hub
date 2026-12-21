//! Bounded finance read views: accounts, month summary, and filtered transactions.
use super::{
    Data, Kind, Snapshot, money,
    rules::{self, Book},
    storage::{COLUMNS, SqlBook, row},
};
use crate::core::{
    dates,
    http::{ApiError, Reply},
};
use rusqlite::{Connection, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

fn page_size() -> usize {
    50
}

pub(super) fn high(c: &Connection) -> Result<i64, ApiError> {
    Ok(c.query_row(
        "SELECT coalesce(max(sequence),0) FROM object_changes WHERE entity_type='finance'",
        [],
        |r| r.get(0),
    )?)
}
pub(super) fn recent(c: &Connection) -> Result<Reply, ApiError> {
    let mut stmt = c.prepare(&format!("SELECT {COLUMNS} FROM finance_entries WHERE deleted=0 AND kind='transaction' ORDER BY updated_at DESC,id LIMIT 5"))?;
    let transactions = stmt
        .query_map([], row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut currencies = BTreeMap::<String, String>::new();
    let mut endpoint = c.prepare("SELECT currency FROM finance_endpoints WHERE id=?1")?;
    for item in &transactions {
        if let Some(transaction) = item.transaction() {
            for leg in [&transaction.from, &transaction.to].into_iter().flatten() {
                currencies.insert(
                    leg.endpoint.clone(),
                    endpoint.query_row([&leg.endpoint], |r| r.get(0))?,
                );
            }
        }
    }
    Ok(Reply::ok(
        json!({"transactions":transactions,"currencies":currencies}),
    ))
}

pub(super) fn reference(c: &Connection) -> Result<Value, ApiError> {
    let zone = dates::hub_zone(c)?;
    let at = dates::utc(std::time::SystemTime::now().into());
    Ok(
        json!({"as_of":at,"today":rules::today(&at, zone).expect("current date"),"time_zone":zone.name()}),
    )
}
fn amount(n: i128) -> Value {
    json!({"exact":money::exact(n),"display":money::display(n)})
}

pub(super) fn read(c: &Connection, id: &str) -> Result<Reply, ApiError> {
    if !crate::core::identity::valid_id(id) {
        return Err(ApiError::bad_request("invalid_finance_id"));
    }
    let s = SqlBook(c)
        .get(id)
        .map_err(|_| ApiError::internal())?
        .filter(|s| !s.deleted)
        .ok_or_else(|| ApiError::not_found("finance_not_found"))?;
    let reference = reference(c)?;
    let mut balances = BTreeMap::new();
    if let Some(Data::Account { currencies, .. }) = &s.data {
        let today = reference["today"].as_str().unwrap();
        for cfg in currencies {
            balances.insert(
                cfg.id.clone(),
                if cfg.start_date.as_str() > today {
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
        json!({"finance":s,"balances":balances,"reference":reference,"reference_sequence":high(c)?}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Accounts {
    #[serde(default)]
    after: String,
    #[serde(default)]
    directory_only: bool,
    #[serde(default = "page_size")]
    limit: usize,
}
pub(super) fn accounts(c: &Connection, q: Accounts) -> Result<Reply, ApiError> {
    if !(1..=100).contains(&q.limit)
        || (!q.after.is_empty() && !crate::core::identity::valid_id(&q.after))
    {
        return Err(ApiError::bad_request("invalid_finance_page"));
    }
    let reference = reference(c)?;
    let today = reference["today"].as_str().unwrap();
    let mut stmt=c.prepare(&format!("SELECT {COLUMNS} FROM finance_entries WHERE kind='account' AND deleted=0 AND id>?1 ORDER BY id LIMIT ?2"))?;
    let mut entries: Vec<_> = stmt
        .query_map((&q.after, q.limit as i64 + 1), row)?
        .collect::<rusqlite::Result<_>>()?;
    let more = entries.len() > q.limit;
    entries.truncate(q.limit);
    let mut page = json!({
        "accounts": entries, "has_more": more, "next_after": entries.last().map(|s| &s.id),
        "reference": reference, "reference_sequence": high(c)?
    });
    if q.directory_only {
        return Ok(Reply::ok(page));
    }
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
    page["balances"] = json!(balances);
    Ok(Reply::ok(page))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Month {
    pub month: String,
}
pub(super) fn summary(c: &Connection, q: Month) -> Result<Reply, ApiError> {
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
        json!({"month":q.month,"currencies":codes,"categories":categories,"reference_sequence":high(c)?,"reference":reference(c)?}),
    ))
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Filter {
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
struct Matches {
    items: Vec<Snapshot>,
    total: usize,
    daily: Value,
    totals: BTreeMap<String, (i128, i128, i128)>,
    categories: BTreeMap<(String, String, bool), i128>,
}
fn add(n: &mut i128, v: i128) -> Result<(), ApiError> {
    *n = n
        .checked_add(v)
        .ok_or_else(|| ApiError::bad_request("money_overflow"))?;
    Ok(())
}
fn parse_money(v: &Option<String>) -> Result<Option<i64>, ApiError> {
    v.as_deref()
        .map(money::Money::parse)
        .transpose()
        .map(|v| v.map(|v| v.0))
        .map_err(ApiError::bad_request)
}
fn matching(c: &Connection, q: &Filter) -> Result<Matches, ApiError> {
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
    let mut lo = parse_money(&q.min_amount)?;
    let mut hi = parse_money(&q.max_amount)?;
    if let Some(n) = parse_money(&q.exact_amount)? {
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
pub(super) fn transactions(c: &Connection, q: Filter) -> Result<Reply, ApiError> {
    let m = matching(c, &q)?;
    let next = q.offset + m.items.len();
    Ok(Reply::ok(
        json!({"transactions":m.items,"total":m.total,"daily":m.daily,"has_more":next<m.total,"next_offset":next,
  "reference_sequence":high(c)?,"reference":reference(c)?}),
    ))
}
pub(super) fn categories(c: &Connection) -> Result<Reply, ApiError> {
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

// Finance search labels use the authoritative stored decimal representation.
pub(super) fn search_label(
    c: &Connection,
    kind: &str,
    d: &Value,
) -> Result<(String, String), ApiError> {
    use crate::core::search::{excerpt, join, text};
    let leg = |value: &Value, label: &str| -> Result<String, ApiError> {
        if value.is_null() {
            return Ok(String::new());
        }
        let currency: String = c.query_row(
            "SELECT currency FROM finance_endpoints WHERE id=?1",
            [text(value, "endpoint")],
            |r| r.get(0),
        )?;
        Ok(format!("{label} {} {currency}", text(value, "amount")))
    };
    let result = match kind {
        "account" => {
            let amounts = d["currencies"]
                .as_array()
                .ok_or_else(ApiError::internal)?
                .iter()
                .map(|v| format!("{} 初始 {}", text(v, "currency"), text(v, "initial")))
                .collect::<Vec<_>>()
                .join(" · ");
            (text(d, "name").into(), format!("账户 · {amounts}"))
        }
        "transaction" => {
            let title = if text(d, "category").is_empty() {
                match text(d, "kind") {
                    "income" => "收入",
                    "expense" => "支出",
                    "transfer" => "转账",
                    _ => "余额调整",
                }
            } else {
                text(d, "category")
            };
            (
                title.into(),
                join(&[
                    text(d, "date"),
                    &leg(&d["from"], "转出")?,
                    &leg(&d["to"], "转入")?,
                    &excerpt(text(d, "note")),
                ]),
            )
        }
        "budget" => (
            format!("{} 预算", text(d, "month")),
            format!("{} {}", text(d, "limit"), text(d, "currency")),
        ),
        "bill_plan" => {
            let revision = d["revisions"]
                .as_array()
                .and_then(|v| v.last())
                .ok_or_else(ApiError::internal)?;
            let terms = &revision["terms"];
            (
                text(terms, "name").into(),
                join(&[
                    "周期计划",
                    text(terms, "amount"),
                    text(terms, "currency"),
                    &excerpt(text(terms, "note")),
                ]),
            )
        }
        "bill_period" => {
            let terms = &d["terms"];
            (
                format!("{} {}", text(terms, "name"), text(d, "month")),
                join(&[
                    if d["handling"]["status"] == "confirmed" {
                        "已确认期次"
                    } else {
                        "已跳过期次"
                    },
                    "计划金额",
                    text(terms, "amount"),
                    text(terms, "currency"),
                ]),
            )
        }
        _ => return Err(ApiError::internal()),
    };
    Ok(result)
}
