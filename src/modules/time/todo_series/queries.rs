use super::{TodoSeries, occurrence_id};
use crate::{
    core::{
        http::{ApiError, Reply},
        identity::valid_id,
    },
    modules::time::{dates, repeat_dates, search::Search},
};
use rusqlite::{Connection, OptionalExtension, Row};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;
#[cfg(test)]
mod tests;
impl TodoSeries {
    pub(crate) fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            version: row.get(1)?,
            deleted: row.get(2)?,
            data: row
                .get::<_, Option<String>>(3)?
                .map(|s| serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery))
                .transpose()?,
        })
    }
}
pub(crate) const LIST_SQL: &str = "SELECT id,version,deleted,data FROM todo_series WHERE deleted=0 AND id>?1 COLLATE BINARY AND instr(lower(json_extract(data,'$.title')),?2)>0 ORDER BY id COLLATE BINARY LIMIT ?3";

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(super) struct List {
    pub after: Option<String>,
    pub limit: Option<u16>,
    pub q: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Range {
    pub(crate) start_date: String,
    pub(crate) end_date: String,
    pub(crate) q: Option<String>,
    pub(crate) project_id: Option<String>,
    pub(crate) parent_id: Option<String>,
}
impl Range {
    pub(crate) fn bounds(&self) -> Result<(chrono::NaiveDate, chrono::NaiveDate), ApiError> {
        let start = dates::date(&self.start_date).map_err(ApiError::bad_request)?;
        let end = dates::date(&self.end_date).map_err(ApiError::bad_request)?;
        if !(1..=366).contains(&(end - start).num_days())
            || self.project_id.as_deref().is_some_and(|id| !valid_id(id))
            || self.parent_id.as_deref().is_some_and(|id| !valid_id(id))
        {
            return Err(ApiError::bad_request("invalid_date_range"));
        }
        Ok((start, end))
    }
}
pub(super) fn read(c: &Connection, id: &str) -> Result<Reply, ApiError> {
    if !valid_id(id) {
        return Err(ApiError::bad_request("invalid_todo_series_id"));
    }
    let series = c
        .query_row(
            "SELECT id,version,deleted,data FROM todo_series WHERE id=?1 AND deleted=0",
            [id],
            TodoSeries::from_row,
        )
        .optional()?
        .ok_or_else(|| ApiError::not_found("todo_series_not_found"))?;
    let locked: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM todos WHERE json_extract(source,'$.series_id')=?1)",
        [id],
        |r| r.get(0),
    )?;
    Ok(Reply::ok(
        json!({"rule_locked":locked||series.data.as_ref().is_some_and(|d|d.ended_on.is_some()),"todo_series":series}),
    ))
}
pub(super) fn list(c: &Connection, q: List) -> Result<Reply, ApiError> {
    let limit = q.limit.unwrap_or(25);
    if !(1..=100).contains(&limit) || q.after.as_deref().is_some_and(|id| !valid_id(id)) {
        return Err(ApiError::bad_request("invalid_todo_series_query"));
    }
    let search = Search::new(q.q.as_deref()).map_err(ApiError::bad_request)?;
    let mut rows = c
        .prepare(LIST_SQL)?
        .query_map(
            (
                q.after.as_deref().unwrap_or(""),
                search.text(),
                i64::from(limit) + 1,
            ),
            TodoSeries::from_row,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let more = rows.len() > usize::from(limit);
    rows.truncate(usize::from(limit));
    let next = if more {
        rows.last().map(|s| s.id.clone())
    } else {
        None
    };
    Ok(Reply::ok(
        json!({"todo_series":rows,"has_more":more,"next_after":next}),
    ))
}
pub(crate) fn occurrences(c: &Connection, range: &Range) -> Result<Vec<Value>, ApiError> {
    let (start, end) = range.bounds()?;
    let search = Search::new(range.q.as_deref()).map_err(ApiError::bad_request)?;
    let series=c.prepare("SELECT id,version,deleted,data FROM todo_series WHERE deleted=0 ORDER BY id COLLATE BINARY LIMIT 1001")?.query_map([],TodoSeries::from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    if series.len() > 1000 {
        return Err(ApiError::bad_request("todo_series_query_limit"));
    }
    let existing=c.prepare("SELECT id FROM todos WHERE source IS NOT NULL AND json_extract(source,'$.nominal_date')>=?1 AND json_extract(source,'$.nominal_date')<?2")?.query_map((&range.start_date,&range.end_date),|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<BTreeSet<_>>>()?;
    let (mut result, mut examined) = (vec![], 0);
    for s in series {
        let d = s.data.as_ref().ok_or_else(ApiError::internal)?;
        if !d.title.to_ascii_lowercase().contains(search.text()) {
            continue;
        }
        if range
            .project_id
            .as_deref()
            .is_some_and(|id| !d.relations.as_ref().is_some_and(|r| r.references(id)))
            || range.parent_id.as_deref().is_some_and(|id| {
                d.relations.as_ref().and_then(|r| r.parent_id.as_deref()) != Some(id)
            })
        {
            continue;
        }
        let anchor = dates::date(&d.start_date).map_err(|_| ApiError::internal())?;
        let mut pos = repeat_dates::seek(anchor, &d.rule, start);
        while let Some(day) = repeat_dates::nominal(anchor, &d.rule, pos) {
            if day >= end {
                break;
            }
            pos += 1;
            examined += 1;
            if examined > 50000 {
                return Err(ApiError::bad_request("todo_series_query_limit"));
            }
            let date = day.to_string();
            if d.ended_on
                .as_deref()
                .is_some_and(|until| date.as_str() > until)
            {
                break;
            }
            let id = occurrence_id(&s.id, &date);
            if existing.contains(&id) {
                continue;
            }
            result.push(json!({"todo_id":id,"series_id":s.id,"series_version":s.version,"nominal_date":date,"title":d.title,"deadline":{"type":"date","date":date},"relations":d.relations,"virtual":true}));
            if result.len() > 10000 {
                return Err(ApiError::bad_request("todo_series_query_limit"));
            }
        }
    }
    result.sort_by_cached_key(|v| {
        (
            v["nominal_date"].as_str().unwrap_or("").to_owned(),
            v["todo_id"].as_str().unwrap_or("").to_owned(),
        )
    });
    Ok(result)
}
pub(super) fn range(c: &Connection, r: Range) -> Result<Reply, ApiError> {
    Ok(Reply::ok(
        json!({"occurrences":occurrences(c,&r)?,"start_date":r.start_date,"end_date":r.end_date}),
    ))
}
