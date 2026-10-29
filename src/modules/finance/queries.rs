use super::{
    model::*,
    money::{self, Money},
    rules::{self, Book},
};
use crate::{
    core::http::{ApiError, Reply},
    modules::time::dates,
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
pub(super) struct SqlBook<'a>(pub &'a Connection);
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
// Storage JSON contains signed i64 units. Public snapshots use decimal strings.
pub(super) fn convert(v: &mut Value, store: bool) -> Result<(), rusqlite::Error> {
    match v {
        Value::Object(m) => {
            for (k, v) in m {
                if ["initial", "amount", "limit"].contains(&k.as_str()) {
                    *v = if store {
                        Value::from(
                            Money::parse(v.as_str().ok_or(rusqlite::Error::InvalidQuery)?)
                                .map_err(|_| rusqlite::Error::InvalidQuery)?
                                .0,
                        )
                    } else {
                        Value::from(money::exact(i128::from(
                            v.as_i64().ok_or(rusqlite::Error::InvalidQuery)?,
                        )))
                    };
                } else {
                    convert(v, store)?;
                }
            }
        }
        Value::Array(a) => {
            for v in a {
                convert(v, store)?;
            }
        }
        _ => {}
    }
    Ok(())
}
pub(super) fn storage_data(data: &Data) -> Result<String, rusqlite::Error> {
    let mut v = serde_json::to_value(data).map_err(|_| rusqlite::Error::InvalidQuery)?;
    convert(&mut v, true)?;
    serde_json::to_string(&v).map_err(|_| rusqlite::Error::InvalidQuery)
}
pub(super) fn encode_snapshot(s: &Snapshot) -> Result<String, rusqlite::Error> {
    let mut v = serde_json::to_value(s).map_err(|_| rusqlite::Error::InvalidQuery)?;
    convert(&mut v, true)?;
    serde_json::to_string(&v).map_err(|_| rusqlite::Error::InvalidQuery)
}
pub(crate) fn decode_snapshot(encoded: &str) -> Result<Snapshot, rusqlite::Error> {
    let mut v: Value = serde_json::from_str(encoded).map_err(|_| rusqlite::Error::InvalidQuery)?;
    convert(&mut v, false)?;
    serde_json::from_value(v).map_err(|_| rusqlite::Error::InvalidQuery)
}
pub(super) fn row(r: &Row<'_>) -> rusqlite::Result<Snapshot> {
    let data: Option<String> = r.get(4)?;
    let data = data
        .map(|s| {
            let mut v: Value =
                serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery)?;
            convert(&mut v, false)?;
            serde_json::from_value(v).map_err(|_| rusqlite::Error::InvalidQuery)
        })
        .transpose()?;
    Ok(Snapshot {
        id: r.get(0)?,
        kind: r.get(1)?,
        version: r.get(2)?,
        deleted: r.get(3)?,
        data,
        created_at: r.get(5)?,
        updated_at: r.get(6)?,
    })
}
pub(super) const COLUMNS: &str = "id,kind,version,deleted,data,created_at,updated_at";
impl Book for SqlBook<'_> {
    fn get(&self, id: &str) -> Result<Option<Snapshot>, String> {
        self.0
            .query_row(
                &format!("SELECT {COLUMNS} FROM finance_entries WHERE id=?1"),
                [id],
                row,
            )
            .optional()
            .map_err(err)
    }
    fn identity(&self, id: &str) -> Result<Option<(String, String)>, String> {
        self.0
            .query_row(
                "SELECT account_id,currency FROM finance_endpoints WHERE id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(err)
    }
    fn endpoint(&self, id: &str) -> Result<Option<(Snapshot, Currency)>, String> {
        let Some((account, _)) = self.identity(id)? else {
            return Ok(None);
        };
        let Some(s) = self.get(&account)? else {
            return Ok(None);
        };
        if let Some(Data::Account { currencies, .. }) = &s.data
            && let Some(c) = currencies.iter().find(|c| c.id == id)
        {
            return Ok(Some((s.clone(), c.clone())));
        }
        Ok(None)
    }
    fn days(&self, id: &str) -> Result<BTreeMap<String, i128>, String> {
        let mut days = BTreeMap::new();
        let mut stmt=self.0.prepare("SELECT date,delta FROM finance_postings WHERE endpoint_id=?1 ORDER BY date,transaction_id").map_err(err)?;
        for pair in stmt
            .query_map([id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
            .map_err(err)?
        {
            let (day, delta) = pair.map_err(err)?;
            let n = days.entry(day).or_insert(0_i128);
            *n = n.checked_add(i128::from(delta)).ok_or("money_overflow")?;
        }
        Ok(days)
    }
    fn budget(&self, month: &str, currency: &str) -> Result<Option<String>, String> {
        self.0.query_row("SELECT id FROM finance_entries WHERE kind='budget' AND deleted=0 AND json_extract(data,'$.month')=?1 AND json_extract(data,'$.currency')=?2",(month,currency),|r|r.get(0)).optional().map_err(err)
    }
}
pub(super) fn high(c: &Connection) -> Result<i64, ApiError> {
    Ok(c.query_row(
        "SELECT coalesce(max(sequence),0) FROM sync_changes",
        [],
        |r| r.get(0),
    )?)
}
pub(super) fn reference() -> Value {
    let at = dates::utc(std::time::SystemTime::now().into());
    json!({"as_of":at,"today":rules::today(&at).expect("current date"),"time_zone":rules::ZONE})
}
pub(super) fn amount(n: i128) -> Value {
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
pub(super) struct Accounts {
    #[serde(default)]
    after: String,
    #[serde(default = "page_size")]
    limit: usize,
}
fn page_size() -> usize {
    50
}
pub(super) fn accounts(c: &Connection, q: Accounts) -> Result<Reply, ApiError> {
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
pub(super) struct Matches {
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
pub(super) fn matching(c: &Connection, q: &Filter) -> Result<Matches, ApiError> {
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
pub(super) fn transactions(c: &Connection, q: Filter) -> Result<Reply, ApiError> {
    let m = matching(c, &q)?;
    let next = q.offset + m.items.len();
    Ok(Reply::ok(
        json!({"transactions":m.items,"total":m.total,"daily":m.daily,"has_more":next<m.total,"next_offset":next,
  "reference_sequence":high(c)?,"reference":reference()}),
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
        json!({"month":q.month,"currencies":codes,"categories":categories,"reference_sequence":high(c)?,"reference":reference()}),
    ))
}
