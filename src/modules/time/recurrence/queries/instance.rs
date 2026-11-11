//! Stable ordinal projection, exception selection and overlap semantics.
use super::series::find;
use crate::{
    core::http::{ApiError, Reply},
    modules::time::{
        events::EventTime,
        recurrence::{
            model::{Instance, Series},
            schedule::Schedule,
        },
    },
};
use chrono::{DateTime, Utc};
use rusqlite::Transaction;
use serde_json::json;
pub(super) fn project(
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
pub(in crate::modules::time::recurrence) fn read_instance(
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
pub(in crate::modules::time::recurrence) fn overlaps(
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
