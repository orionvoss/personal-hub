//! Finite, read-only projections of the existing domain authorities.
use crate::core::{
    http::{ApiError, Reply},
    identity::{self, Credential, Scope, valid_id},
    storage::Database,
    sync,
};
use axum::{
    Router,
    extract::{Query, State, rejection::QueryRejection},
    http::HeaderMap,
    routing::get,
};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Serialize)]
pub(crate) struct Item {
    pub(crate) kind: &'static str,
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) detail: String,
    pub(crate) href: String,
}

pub(crate) struct SearchSource {
    pub(crate) kind: &'static str,
    pub(crate) scope: Scope,
    pub(crate) exact_sql: &'static str,
    pub(crate) list_sql: &'static str,
    pub(crate) project: fn(&Connection, String, String, String) -> Result<Item, ApiError>,
}

pub(crate) fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}

pub(crate) fn excerpt(s: &str) -> String {
    let mut chars = s.chars();
    let mut out: String = chars.by_ref().take(160).collect();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

pub(crate) fn join(fields: &[&str]) -> String {
    fields
        .iter()
        .filter(|s| !s.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" · ")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Search {
    #[serde(default)]
    q: String,
    kind: Option<String>,
    limit: Option<u16>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reference {
    kind: String,
    id: String,
}

pub(crate) fn routes(sources: &'static [&'static SearchSource]) -> Router<Arc<Database>> {
    Router::new()
        .route(
            "/search",
            get(move |state, headers, q| search(state, headers, q, sources)),
        )
        .route(
            "/references",
            get(move |state, headers, q| reference(state, headers, q, sources)),
        )
}

fn find_source(
    sources: &'static [&'static SearchSource],
    kind: &str,
) -> Option<&'static SearchSource> {
    sources.iter().copied().find(|s| s.kind == kind)
}

async fn search(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    q: Result<Query<Search>, QueryRejection>,
    sources: &'static [&'static SearchSource],
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    identity::authorized_read(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        let Query(q) = q.map_err(|_| ApiError::bad_request("invalid_search_query"))?;
        let limit = q.limit.unwrap_or(20);
        if !(1..=50).contains(&limit)
            || q.q.len() > 256
            || q.q.contains('\0')
            || (q.q.trim().is_empty() && q.kind.is_none())
        {
            return Err(ApiError::bad_request("invalid_search_query"));
        }
        let needle = q.q.trim().to_ascii_lowercase();
        let cap = usize::from(limit);
        let (items, has_more) = if let Some(kind) = q.kind.as_deref() {
            let source = find_source(sources, kind)
                .ok_or_else(|| ApiError::bad_request("invalid_search_query"))?;
            device.access_scope.check(source.scope)?;
            let mut items = select(tx, source, None, &needle, cap + 1)?;
            let has_more = items.len() > cap;
            items.truncate(cap);
            (items, has_more)
        } else {
            let mut ordered: Vec<_> = sources
                .iter()
                .copied()
                .filter(|source| device.access_scope.allows(source.scope))
                .collect();
            ordered.sort_by_key(|source| source.kind);
            let mut buckets = Vec::with_capacity(ordered.len());
            for source in ordered {
                buckets.push(select(tx, source, None, &needle, cap + 1)?);
            }
            allocate_fair(buckets, cap)
        };
        Ok(Reply::ok(
            json!({"items":items,"has_more":has_more,"sequence":sequence(tx)?}),
        ))
    })
    .await
}

async fn reference(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    q: Result<Query<Reference>, QueryRejection>,
    sources: &'static [&'static SearchSource],
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    identity::authorized_read(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        let Query(q) = q.map_err(|_| ApiError::bad_request("invalid_reference_query"))?;
        let source = find_source(sources, &q.kind)
            .ok_or_else(|| ApiError::bad_request("invalid_reference_query"))?;
        if !valid_id(&q.id) {
            return Err(ApiError::bad_request("invalid_reference_query"));
        }
        let item = select(tx, source, Some(&q.id), "", 1)?.into_iter().next();
        Ok(Reply::ok(json!({"item":item,"sequence":sequence(tx)?})))
    })
    .await
}

fn sequence(c: &Connection) -> Result<i64, ApiError> {
    Ok(c.query_row(
        "SELECT coalesce(max(sequence),0) FROM object_changes",
        [],
        |r| r.get(0),
    )?)
}

fn select(
    c: &Connection,
    source: &SearchSource,
    id: Option<&str>,
    q: &str,
    limit: usize,
) -> Result<Vec<Item>, ApiError> {
    // The projections are explicit and bounded. No user-supplied table, field or relationship is executed.
    let sql = if id.is_some() {
        source.exact_sql
    } else {
        source.list_sql
    };
    let mut statement = c.prepare(sql)?;
    // Decode and discard each source row before fetching the next. Only short
    // result projections accumulate, not a page of complete notes/mail bodies.
    let rows = statement.query_map(rusqlite::params![id, q, limit as i64], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
    rows.map(|row| {
        let (id, subkind, encoded) = row?;
        (source.project)(c, id, subkind, encoded)
    })
    .collect()
}

fn allocate_fair<T>(buckets: Vec<Vec<T>>, limit: usize) -> (Vec<T>, bool) {
    let total_hits: usize = buckets.iter().map(Vec::len).sum();
    let has_more = total_hits > limit;
    let mut quotas = vec![0usize; buckets.len()];
    let mut allocated = 0usize;
    while allocated < limit {
        let mut progressed = false;
        for (index, bucket) in buckets.iter().enumerate() {
            if quotas[index] < bucket.len() {
                quotas[index] += 1;
                allocated += 1;
                progressed = true;
                if allocated == limit {
                    break;
                }
            }
        }
        if !progressed {
            break;
        }
    }
    let mut items = Vec::with_capacity(allocated);
    for (bucket, quota) in buckets.into_iter().zip(quotas) {
        items.extend(bucket.into_iter().take(quota));
    }
    (items, has_more)
}

#[cfg(test)]
mod tests {
    use super::allocate_fair;

    #[test]
    fn allocate_fair_balances_modules_and_fills_spare_capacity() {
        let (items, more) = allocate_fair(
            vec![vec!["e1", "e2", "e3", "e4", "e5", "e6"], vec!["t1", "t2"]],
            5,
        );
        assert_eq!(items, vec!["e1", "e2", "e3", "t1", "t2"]);
        assert!(more);

        let (single, more) = allocate_fair(
            vec![vec![], vec!["t1", "t2", "t3", "t4", "t5", "t6"], vec![]],
            5,
        );
        assert_eq!(single, vec!["t1", "t2", "t3", "t4", "t5"]);
        assert!(more);

        let (partial, more) = allocate_fair(vec![vec!["e1", "e2"], vec!["t1"]], 5);
        assert_eq!(partial, vec!["e1", "e2", "t1"]);
        assert!(!more);

        let (empty, more) = allocate_fair::<&str>(vec![vec![], vec![]], 5);
        assert!(empty.is_empty());
        assert!(!more);
    }
}
