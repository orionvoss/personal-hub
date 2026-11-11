//! Read authoritative series, lightweight pages and explicit exception metadata.
use crate::{
    core::{
        http::{ApiError, Reply},
        identity::valid_id,
    },
    modules::time::{
        recurrence::{model::Series, schedule::Schedule},
        search::Search,
    },
};
use rusqlite::{OptionalExtension, Row, Transaction};
use serde_json::json;
impl Series {
    pub(crate) fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let encoded: Option<String> = row.get(3)?;
        let data = encoded
            .map(|s| {
                serde_json::from_str(&s).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        3,
                        rusqlite::types::Type::Text,
                        Box::new(e),
                    )
                })
            })
            .transpose()?;
        Ok(Self {
            id: row.get(0)?,
            version: row.get(1)?,
            deleted: row.get(2)?,
            data,
        })
    }
}
pub(in crate::modules::time::recurrence) fn find(
    tx: &Transaction<'_>,
    id: &str,
) -> Result<Option<Series>, ApiError> {
    if !valid_id(id) {
        return Err(ApiError::bad_request("invalid_series_id"));
    }
    Ok(tx
        .query_row(
            "SELECT id,version,deleted,data FROM calendar_series WHERE id=?1",
            [id],
            Series::from_row,
        )
        .optional()?)
}
pub(in crate::modules::time::recurrence) fn read(
    tx: &Transaction<'_>,
    id: &str,
) -> Result<Reply, ApiError> {
    let series = find(tx, id)?
        .filter(|s| !s.deleted)
        .ok_or_else(|| ApiError::not_found("series_not_found"))?;
    Ok(Reply::ok(json!({"series":series})))
}
pub(in crate::modules::time::recurrence) fn list(
    tx: &Transaction<'_>,
    query: crate::modules::time::recurrence::model::List,
) -> Result<Reply, ApiError> {
    let after = query.after.as_deref().unwrap_or("");
    if query.after.is_some() && !valid_id(after) {
        return Err(ApiError::bad_request("invalid_series_cursor"));
    }
    let limit = query.limit.unwrap_or(25);
    if !(1..=100).contains(&limit) {
        return Err(ApiError::bad_request("invalid_series_page_limit"));
    }
    let search = Search::new(query.q.as_deref()).map_err(ApiError::bad_request)?;
    // Page lightweight summaries, never download all complete aggregates.
    // ID seek pagination and filtering are independent of the visible window.
    let mut statement = tx.prepare(
        "SELECT id,version,json_extract(data,'$.event'),
        json_extract(data,'$.rule'),json_array_length(data,'$.exceptions')
        FROM calendar_series WHERE deleted=0 AND id>?1 COLLATE BINARY
        AND (instr(lower(id),?2)>0 OR instr(lower(json_extract(data,'$.event.title')),?2)>0
          OR instr(lower(coalesce(json_extract(data,'$.event.description'),'')),?2)>0
          OR instr(lower(coalesce(json_extract(data,'$.event.location'),'')),?2)>0)
        ORDER BY id COLLATE BINARY LIMIT ?3",
    )?;
    let mut rows = statement.query((after, search.text(), i64::from(limit) + 1))?;
    let mut summaries = Vec::new();
    while let Some(row) = rows.next()? {
        let event: crate::modules::time::events::EventData =
            serde_json::from_str(&row.get::<_, String>(2)?).map_err(|_| ApiError::internal())?;
        let rule: crate::modules::time::recurrence::model::Rule =
            serde_json::from_str(&row.get::<_, String>(3)?).map_err(|_| ApiError::internal())?;
        summaries.push(json!({"id":row.get::<_,String>(0)?,"version":row.get::<_,i64>(1)?,
            "title":event.title,"time":event.time,"rule":rule,"exception_count":row.get::<_,u32>(4)?}));
    }
    let has_more = summaries.len() > usize::from(limit);
    summaries.truncate(usize::from(limit));
    let next_after = summaries
        .last()
        .map(|v| v["id"].clone())
        .unwrap_or_else(|| json!(after));
    Ok(Reply::ok(
        json!({"series":summaries,"next_after":next_after,"has_more":has_more}),
    ))
}

pub(in crate::modules::time::recurrence) fn exceptions(
    tx: &Transaction<'_>,
    id: &str,
) -> Result<Reply, ApiError> {
    let series = find(tx, id)?
        .filter(|s| !s.deleted)
        .ok_or_else(|| ApiError::not_found("series_not_found"))?;
    let data = series.data.as_ref().ok_or_else(ApiError::internal)?;
    let schedule = Schedule::new(&data.event, &data.rule).map_err(|_| ApiError::internal())?;
    let mut positions = Vec::new();
    for exception in &data.exceptions {
        let nominal = schedule
            .nominal(exception.position)
            .ok_or_else(ApiError::internal)?;
        let default = schedule
            .event(exception.position)
            .map_err(ApiError::bad_request)?;
        positions.push(
            json!({"position":exception.position,"nominal_date":nominal.to_string(),
            "default_time":default.map(|e| e.time)}),
        );
    }
    // Existing aggregate limit (256 exceptions / 256 KiB), plus bounded original
    // position/time metadata. None means that the default slot is a DST gap.
    Ok(Reply::ok(json!({"series":series,"positions":positions})))
}
