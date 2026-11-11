//! Window seeking and bounded expansion, including independently moved exceptions.
use super::{RESULT_LIMIT, instance::project_with_schedule, overlaps};
use crate::{
    core::http::ApiError,
    modules::time::{
        dates,
        events::EventTime,
        recurrence::{
            model::{Instance, Series},
            schedule::Schedule,
        },
        search::Search,
    },
};
use chrono::{Datelike, Duration};
use rusqlite::Transaction;
use serde_json::Value;

const SERIES_LIMIT: i64 = 1000;
const WORK_LIMIT: usize = 50_000;

#[cfg(test)]
mod tests;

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
fn push_visible(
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
