//! Stored series, stable single instances and bounded calendar-window queries.
use super::{Instance, List, Rule, Schedule, Series};
use crate::{
    core::{
        http::{ApiError, Reply},
        identity::valid_id,
    },
    modules::time::{
        Search, dates,
        events::{EventData, EventTime},
    },
};
use chrono::{DateTime, Datelike, Duration, Utc};
use rusqlite::{OptionalExtension, Row, Transaction};
use serde_json::{Value, json};

const RESULT_LIMIT: usize = 10_000;
const SERIES_LIMIT: i64 = 1000;
const WORK_LIMIT: usize = 50_000;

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

pub(super) fn find(tx: &Transaction<'_>, id: &str) -> Result<Option<Series>, ApiError> {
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
pub(super) fn read(tx: &Transaction<'_>, id: &str) -> Result<Reply, ApiError> {
    let series = find(tx, id)?
        .filter(|s| !s.deleted)
        .ok_or_else(|| ApiError::not_found("series_not_found"))?;
    Ok(Reply::ok(json!({"series":series})))
}
pub(super) fn list(tx: &Transaction<'_>, query: List) -> Result<Reply, ApiError> {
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
        let event: EventData =
            serde_json::from_str(&row.get::<_, String>(2)?).map_err(|_| ApiError::internal())?;
        let rule: Rule =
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

pub(super) fn exceptions(tx: &Transaction<'_>, id: &str) -> Result<Reply, ApiError> {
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

fn project(
    series: &Series,
    position: u32,
    upper: Option<DateTime<Utc>>,
) -> Result<Option<Instance>, ApiError> {
    let Some(data) = &series.data else {
        return Ok(None);
    };
    let schedule = Schedule::new(&data.event, &data.rule).map_err(|_| ApiError::internal())?;
    project_with_schedule(series, &schedule, position, upper)
}

pub(super) fn project_with_schedule(
    series: &Series,
    schedule: &Schedule<'_>,
    position: u32,
    upper: Option<DateTime<Utc>>,
) -> Result<Option<Instance>, ApiError> {
    let Some(data) = &series.data else {
        return Ok(None);
    };
    let Some(nominal) = schedule.nominal(position) else {
        return Ok(None);
    };
    let exception = data
        .exceptions
        .binary_search_by_key(&position, |ex| ex.position)
        .ok()
        .map(|i| &data.exceptions[i]);
    let event = if let Some(ex) = exception {
        ex.data.clone()
    } else {
        schedule
            .event_before(position, upper)
            .map_err(ApiError::bad_request)?
    };
    Ok(event.map(|event| Instance {
        id: format!("s:{}:{}", series.id, position),
        version: series.version,
        deleted: false,
        data: event,
        series_id: series.id.clone(),
        position,
        nominal_date: nominal.to_string(),
        exception: exception.is_some(),
        rule: data.rule.clone(),
    }))
}
pub(super) fn read_instance(
    tx: &Transaction<'_>,
    id: &str,
    position: u32,
) -> Result<Reply, ApiError> {
    let series = find(tx, id)?
        .filter(|s| !s.deleted)
        .ok_or_else(|| ApiError::not_found("series_not_found"))?;
    let instance = project(&series, position, None)?
        .ok_or_else(|| ApiError::not_found("instance_not_found"))?;
    Ok(Reply::ok(json!({"instance":instance})))
}
fn overlaps(data: &EventData, start: &str, end: &str, from: &str, until: &str) -> bool {
    match &data.time {
        EventTime::Timed {
            start_at, end_at, ..
        } => start_at.as_str() < until && end_at.as_str() > from,
        EventTime::Instant { at, .. } => from <= at.as_str() && at.as_str() < until,
        EventTime::Date { date } => start <= date.as_str() && date.as_str() < end,
        EventTime::AllDay {
            start_date,
            end_date,
        } => start_date.as_str() < end && end_date.as_str() > start,
    }
}

pub(in crate::modules::time) fn instances(
    tx: &Transaction<'_>,
    start: &str,
    end: &str,
    from: &str,
    until: &str,
    search: &Search,
) -> Result<Vec<Value>, ApiError> {
    let count: i64 = tx.query_row(
        "SELECT count(*) FROM (SELECT 1 FROM calendar_series WHERE deleted=0 LIMIT 1001)",
        [],
        |r| r.get(0),
    )?;
    if count > SERIES_LIMIT {
        return Err(ApiError::bad_request("recurrence_query_limit"));
    }
    let mut statement=tx.prepare("SELECT id,version,deleted,data FROM calendar_series WHERE deleted=0 ORDER BY id COLLATE BINARY")?;
    let mut result = Vec::new();
    let mut work = 0;
    let upper = dates::instant(until).map_err(ApiError::bad_request)?;
    for series in statement.query_map([], Series::from_row)? {
        let series = series?;
        let data = series.data.as_ref().ok_or_else(ApiError::internal)?;
        let schedule = Schedule::new(&data.event, &data.rule).map_err(|_| ApiError::internal())?;
        let (low, high) = match &data.event.time {
            EventTime::Timed { time_zone, .. } | EventTime::Instant { time_zone, .. } => {
                let tz = dates::zone(time_zone).map_err(|_| ApiError::internal())?;
                (
                    dates::instant(from)
                        .map_err(|_| ApiError::internal())?
                        .with_timezone(&tz)
                        .date_naive(),
                    dates::instant(until)
                        .map_err(|_| ApiError::internal())?
                        .with_timezone(&tz)
                        .date_naive(),
                )
            }
            EventTime::AllDay { .. } | EventTime::Date { .. } => (
                dates::date(start).map_err(ApiError::bad_request)?,
                dates::date(end).map_err(ApiError::bad_request)?,
            ),
        };
        let low = low
            .checked_sub_signed(Duration::days(schedule.lookback_days()))
            .filter(|d| d.year() > 0)
            .unwrap_or(schedule.anchor().min(low));
        let date_based = matches!(
            data.event.time,
            EventTime::AllDay { .. } | EventTime::Date { .. }
        );
        let mut position = schedule.seek(low);
        while schedule
            .nominal(position)
            .is_some_and(|d| if date_based { d < high } else { d <= high })
        {
            work += 1;
            if work > WORK_LIMIT {
                return Err(ApiError::bad_request("recurrence_query_limit"));
            }
            if data
                .exceptions
                .binary_search_by_key(&position, |ex| ex.position)
                .is_err()
            {
                push_visible(
                    &mut result,
                    project_with_schedule(&series, &schedule, position, Some(upper))?,
                    start,
                    end,
                    from,
                    until,
                    search,
                )?;
            }
            position += 1;
        }
        // Moved exceptions are tested independently of the nominal window.
        for ex in &data.exceptions {
            work += 1;
            if work > WORK_LIMIT {
                return Err(ApiError::bad_request("recurrence_query_limit"));
            }
            if !ex.cancelled {
                push_visible(
                    &mut result,
                    project_with_schedule(&series, &schedule, ex.position, Some(upper))?,
                    start,
                    end,
                    from,
                    until,
                    search,
                )?;
            }
        }
    }
    Ok(result)
}
pub(super) fn push_visible(
    result: &mut Vec<Value>,
    instance: Option<Instance>,
    start: &str,
    end: &str,
    from: &str,
    until: &str,
    search: &Search,
) -> Result<(), ApiError> {
    if let Some(instance) =
        instance.filter(|e| overlaps(&e.data, start, end, from, until) && search.event(&e.data))
    {
        if result.len() >= RESULT_LIMIT {
            return Err(ApiError::bad_request("recurrence_query_limit"));
        }
        result.push(serde_json::to_value(instance).map_err(|_| ApiError::internal())?);
    }
    Ok(())
}
