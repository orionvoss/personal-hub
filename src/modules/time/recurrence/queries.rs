use super::{
    model::{Instance, Series},
    schedule::Schedule,
};
use crate::{
    core::{
        http::{ApiError, Reply},
        identity::valid_id,
    },
    modules::time::{dates, events::EventTime},
};
use chrono::{DateTime, Datelike, Duration, Utc};
use rusqlite::{OptionalExtension, Row, Transaction};
use serde_json::{Value, json};

pub(super) const RESULT_LIMIT: usize = 10_000;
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
fn project(
    series: &Series,
    position: u32,
    upper: Option<DateTime<Utc>>,
) -> Result<Option<Instance>, ApiError> {
    let Some(data) = &series.data else {
        return Ok(None);
    };
    let schedule = Schedule::new(&data.event, &data.rule).map_err(|_| ApiError::internal())?;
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
pub(super) fn overlaps(
    data: &crate::modules::time::events::EventData,
    start: &str,
    end: &str,
    from: &str,
    until: &str,
) -> bool {
    match &data.time {
        EventTime::Timed {
            start_at, end_at, ..
        } => start_at.as_str() < until && end_at.as_str() > from,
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
            EventTime::Timed { time_zone, .. } => {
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
            EventTime::AllDay { .. } => (
                dates::date(start).map_err(ApiError::bad_request)?,
                dates::date(end).map_err(ApiError::bad_request)?,
            ),
        };
        let low = low
            .checked_sub_signed(Duration::days(schedule.lookback_days()))
            .filter(|d| d.year() > 0)
            .unwrap_or(schedule.anchor().min(low));
        let all_day = matches!(data.event.time, EventTime::AllDay { .. });
        let mut position = schedule.seek(low);
        while schedule
            .nominal(position)
            .is_some_and(|d| if all_day { d < high } else { d <= high })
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
                    project(&series, position, Some(upper))?,
                    start,
                    end,
                    from,
                    until,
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
                    project(&series, ex.position, Some(upper))?,
                    start,
                    end,
                    from,
                    until,
                )?;
            }
        }
    }
    Ok(result)
}
fn push_visible(
    result: &mut Vec<Value>,
    instance: Option<Instance>,
    start: &str,
    end: &str,
    from: &str,
    until: &str,
) -> Result<(), ApiError> {
    if let Some(instance) = instance.filter(|e| overlaps(&e.data, start, end, from, until)) {
        if result.len() >= RESULT_LIMIT {
            return Err(ApiError::bad_request("recurrence_query_limit"));
        }
        result.push(serde_json::to_value(instance).map_err(|_| ApiError::internal())?);
    }
    Ok(())
}
