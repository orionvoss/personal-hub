//! Repeating series authority, stable ordinal slots, rules, and schedule arithmetic.
pub(crate) mod http;
mod queries;
#[cfg(test)]
mod tests;

pub(crate) use super::dates::{Ending, Frequency, Rule};
pub(super) use queries::instances;

use crate::{
    core::{
        http::{ApiError, Reply},
        identity::{Device, Scope, valid_id},
    },
    modules::time::{
        dates,
        events::{EventData, EventTime},
    },
};
use chrono::{DateTime, Datelike, Duration, LocalResult, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Exception {
    pub(crate) position: u32,
    pub(crate) cancelled: bool,
    pub(crate) data: Option<EventData>,
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct SeriesData {
    pub(crate) event: EventData,
    pub(crate) rule: Rule,
    pub(crate) exceptions: Vec<Exception>,
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Series {
    pub(crate) id: String,
    pub(crate) version: i64,
    pub(crate) deleted: bool,
    pub(crate) data: Option<SeriesData>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Mutation {
    pub(crate) request_id: String,
    pub(crate) series_id: String,
    pub(crate) base_version: i64,
    pub(crate) operation: Operation,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Operation {
    Create { event: EventData, rule: Rule },
    Replace { event: EventData, rule: Rule },
    Delete {},
    ReplaceInstance { position: u32, data: EventData },
    CancelInstance { position: u32 },
    RestoreInstance { position: u32 },
}
#[derive(Serialize)]
struct Instance {
    pub id: String,
    pub version: i64,
    pub deleted: bool,
    pub data: EventData,
    pub series_id: String,
    pub position: u32,
    pub nominal_date: String,
    pub exception: bool,
    pub rule: Rule,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    pub after: Option<String>,
    pub limit: Option<u16>,
    pub q: Option<String>,
}

pub(crate) fn sync_canonical(command: serde_json::Value) -> Result<String, ApiError> {
    let mut command: Mutation = serde_json::from_value(command)
        .map_err(|_| ApiError::bad_request("invalid_decision_command"))?;
    command.normalize().map_err(ApiError::bad_request)?;
    serde_json::to_string(&command).map_err(|_| ApiError::internal())
}
pub(crate) fn sync_command(
    tx: &rusqlite::Transaction<'_>,
    device: Device,
    command: serde_json::Value,
) -> Result<Reply, ApiError> {
    http::mutate(
        tx,
        device,
        serde_json::from_value(command)
            .map_err(|_| ApiError::bad_request("invalid_decision_command"))?,
    )
}

fn decode_sync_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<serde_json::Value> {
    let encoded: Option<String> = row.get("series_data")?;
    let data = encoded
        .map(|s| serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery))
        .transpose()?;
    Ok(serde_json::json!(Series {
        id: row.get("series_id")?,
        version: row.get("version")?,
        deleted: row.get("deleted")?,
        data,
    }))
}

fn local_candidate(base: &serde_json::Value, command: &serde_json::Value) -> serde_json::Value {
    let mut local = crate::core::sync::conflicts::base_candidate("series_id", base, command);
    let op = &command["operation"];
    match op["type"].as_str().unwrap_or("") {
        "create" | "replace" => {
            if local["data"].is_null() {
                local["data"] = serde_json::json!({"exceptions": []});
            }
            local["data"]["event"] = op["event"].clone();
            local["data"]["rule"] = op["rule"].clone();
        }
        "delete" => {
            local["deleted"] = serde_json::json!(true);
            local["data"] = serde_json::Value::Null;
        }
        _ => return crate::core::sync::conflicts::explicit_candidate(base, op),
    }
    local
}

pub(crate) const SYNC_ENTITY: crate::core::sync::EntityAdapter = crate::core::sync::EntityAdapter {
    entity_type: "series",
    scope: Scope::Time,
    min_schema: 7,
    sync_id_column: "series_id",
    command_id_field: "series_id",
    request_table: "series_requests",
    sync_columns: &[(7, "series_id"), (7, "series_data")],
    decode_sync_row,
    sync_canonical,
    sync_command,
    local_candidate,
    validate_decision: None,
    validate_current: None,
    recheck_decision_on_apply: false,
    check_backup_decision_current: None,
    dedicated_channel_reject: None,
    redact_conflict_detail: None,
    enrich_conflict_detail: None,
    receipt_sequence_sql: None,
};

const MAX_EXCEPTIONS: usize = 256;
const MAX_BYTES: usize = 262_144;
const MAX_POSITION: u32 = 4_000_000;

fn normalize(event: &mut EventData, rule: &mut Rule) -> Result<(), &'static str> {
    event.normalize()?;
    if !(1..=dates::MAX_STORED_INTERVAL).contains(&rule.interval) {
        return Err("invalid_recurrence_interval");
    }
    if matches!(rule.frequency, Frequency::Weekly) {
        if rule.weekdays.is_empty() || rule.weekdays.iter().any(|d| !(1..=7).contains(d)) {
            return Err("invalid_recurrence_weekdays");
        }
        rule.weekdays.sort_unstable();
        if rule.weekdays.windows(2).any(|w| w[0] == w[1]) {
            return Err("invalid_recurrence_weekdays");
        }
    } else if !rule.weekdays.is_empty() {
        return Err("invalid_recurrence_weekdays");
    }
    let schedule = Schedule::new(event, rule)?;
    if matches!(rule.frequency, Frequency::Weekly) && !rule.weekdays.contains(&schedule.weekday()) {
        return Err("recurrence_start_weekday_required");
    }
    match &rule.ending {
        Ending::Count { count } if !(1..=1_000_000).contains(count) => {
            return Err("invalid_recurrence_count");
        }
        Ending::Until { date } if dates::date(date)? < schedule.anchor() => {
            return Err("invalid_recurrence_until");
        }
        _ => {}
    }
    Ok(())
}
impl Series {
    pub(crate) fn valid(&self) -> bool {
        if !valid_id(&self.id) || self.version < 1 {
            return false;
        }
        let Some(data) = &self.data else {
            return self.deleted;
        };
        if self.deleted || data.exceptions.len() > MAX_EXCEPTIONS {
            return false;
        }
        let mut event = data.event.clone();
        let mut rule = data.rule.clone();
        if normalize(&mut event, &mut rule).is_err() || event != data.event || rule != data.rule {
            return false;
        }
        let Ok(schedule) = Schedule::new(&event, &rule) else {
            return false;
        };
        let mut prior = None;
        for ex in &data.exceptions {
            if prior.is_some_and(|p| ex.position <= p)
                || schedule.nominal(ex.position).is_none()
                || if ex.cancelled {
                    ex.data.is_some()
                } else {
                    !ex.data.as_ref().is_some_and(EventData::valid)
                }
            {
                return false;
            }
            prior = Some(ex.position);
        }
        serde_json::to_vec(data).is_ok_and(|v| v.len() <= MAX_BYTES)
    }
}
impl Mutation {
    pub(crate) fn is_restore(&self) -> bool {
        matches!(self.operation, Operation::RestoreInstance { .. })
    }
    pub(crate) fn normalize(&mut self) -> Result<(), &'static str> {
        if !valid_id(&self.request_id) || !valid_id(&self.series_id) || self.base_version < 0 {
            return Err("invalid_series_mutation");
        }
        match &mut self.operation {
            Operation::Create { event, rule } => {
                if self.base_version != 0 {
                    return Err("invalid_series_mutation");
                }
                normalize(event, rule)?;
            }
            Operation::Replace { event, rule } => normalize(event, rule)?,
            Operation::ReplaceInstance { position, data } => {
                if *position >= MAX_POSITION {
                    return Err("invalid_instance_position");
                }
                data.normalize()?;
            }
            Operation::CancelInstance { position } | Operation::RestoreInstance { position }
                if *position >= MAX_POSITION =>
            {
                return Err("invalid_instance_position");
            }
            _ => {}
        }
        Ok(())
    }
    pub(crate) fn apply(&self, current: Option<&Series>) -> Result<Series, &'static str> {
        if current.is_some_and(|s| s.deleted) {
            return Err("series_deleted");
        }
        if current.map_or(0, |s| s.version) != self.base_version
            || (current.is_none() && !matches!(self.operation, Operation::Create { .. }))
            || (current.is_some() && matches!(self.operation, Operation::Create { .. }))
        {
            return Err("version_conflict");
        }
        let version = self
            .base_version
            .checked_add(1)
            .ok_or("version_exhausted")?;
        let mut next = Series {
            id: self.series_id.clone(),
            version,
            deleted: false,
            data: current.and_then(|s| s.data.clone()),
        };
        match &self.operation {
            Operation::Create { event, rule } => {
                next.data = Some(SeriesData {
                    event: event.clone(),
                    rule: rule.clone(),
                    exceptions: vec![],
                })
            }
            Operation::Replace { event, rule } => {
                let data = next.data.as_mut().ok_or("version_conflict")?;
                if !data.exceptions.is_empty()
                    && (rule != &data.rule || event.time != data.event.time)
                {
                    return Err("series_schedule_locked");
                }
                data.event = event.clone();
                data.rule = rule.clone();
            }
            Operation::Delete {} => {
                next.deleted = true;
                next.data = None;
            }
            Operation::RestoreInstance { position } => {
                let data = next.data.as_mut().ok_or("version_conflict")?;
                let index = data
                    .exceptions
                    .binary_search_by_key(position, |ex| ex.position)
                    .map_err(|_| "exception_not_found")?;
                data.exceptions.remove(index);
            }
            Operation::ReplaceInstance { position, .. }
            | Operation::CancelInstance { position } => {
                let data = next.data.as_mut().ok_or("version_conflict")?;
                let schedule = Schedule::new(&data.event, &data.rule)?;
                if schedule.nominal(*position).is_none() {
                    return Err("instance_not_found");
                }
                let index = data
                    .exceptions
                    .binary_search_by_key(position, |ex| ex.position);
                if index.is_ok_and(|i| data.exceptions[i].cancelled) {
                    return Err("instance_cancelled");
                }
                if index.is_err() && schedule.event(*position)?.is_none() {
                    return Err("instance_not_found");
                }
                let exception = match &self.operation {
                    Operation::ReplaceInstance { data, .. } => Exception {
                        position: *position,
                        cancelled: false,
                        data: Some(data.clone()),
                    },
                    _ => Exception {
                        position: *position,
                        cancelled: true,
                        data: None,
                    },
                };
                match index {
                    Ok(i) => data.exceptions[i] = exception,
                    Err(i) => {
                        if data.exceptions.len() >= MAX_EXCEPTIONS {
                            return Err("recurrence_exception_limit");
                        }
                        data.exceptions.insert(i, exception);
                    }
                }
            }
        }
        if next
            .data
            .as_ref()
            .is_some_and(|d| serde_json::to_vec(d).map_or(true, |v| v.len() > MAX_BYTES))
        {
            return Err("recurrence_exception_limit");
        }
        Ok(next)
    }
}

#[cfg(test)]
std::thread_local! {
    static CONSTRUCTIONS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn take_construction_count() -> u64 {
    CONSTRUCTIONS.with(|count| count.replace(0))
}

// Direct slot arithmetic and logarithmic window seeking, never scanning from DTSTART.
struct Schedule<'a> {
    event: &'a EventData,
    rule: &'a Rule,
    anchor: NaiveDate,
    start: Option<DateTime<Utc>>,
    tz: Option<Tz>,
    duration: Duration,
}
impl<'a> Schedule<'a> {
    fn new(event: &'a EventData, rule: &'a Rule) -> Result<Self, &'static str> {
        #[cfg(test)]
        CONSTRUCTIONS.with(|count| count.set(count.get() + 1));
        let (anchor, start, tz, duration) = match &event.time {
            EventTime::Timed {
                start_at,
                end_at,
                time_zone,
            } => {
                let start = dates::instant(start_at)?;
                let end = dates::instant(end_at)?;
                let tz = dates::zone(time_zone)?;
                (
                    start.with_timezone(&tz).date_naive(),
                    Some(start),
                    Some(tz),
                    end - start,
                )
            }
            EventTime::Instant { at, time_zone } => {
                let start = dates::instant(at)?;
                let tz = dates::zone(time_zone)?;
                (
                    start.with_timezone(&tz).date_naive(),
                    Some(start),
                    Some(tz),
                    Duration::zero(),
                )
            }
            EventTime::Date { date } => (dates::date(date)?, None, None, Duration::zero()),
            EventTime::AllDay {
                start_date,
                end_date,
            } => {
                let a = dates::date(start_date)?;
                let b = dates::date(end_date)?;
                (a, None, None, b - a)
            }
        };
        if !(1..=9999).contains(&anchor.year())
            || duration < Duration::zero()
            || duration > Duration::days(366)
        {
            return Err("invalid_recurrence_duration");
        }
        Ok(Self {
            event,
            rule,
            anchor,
            start,
            tz,
            duration,
        })
    }
    fn anchor(&self) -> NaiveDate {
        self.anchor
    }
    fn weekday(&self) -> u32 {
        self.anchor.weekday().number_from_monday()
    }
    fn lookback_days(&self) -> i64 {
        self.duration.num_days() + 3
    }
    fn nominal(&self, position: u32) -> Option<NaiveDate> {
        dates::nominal(self.anchor, self.rule, position)
    }
    fn seek(&self, lower: NaiveDate) -> u32 {
        dates::seek(self.anchor, self.rule, lower)
    }
    fn event(&self, position: u32) -> Result<Option<EventData>, &'static str> {
        self.event_before(position, None)
    }
    fn event_before(
        &self,
        position: u32,
        upper: Option<DateTime<Utc>>,
    ) -> Result<Option<EventData>, &'static str> {
        let Some(day) = self.nominal(position) else {
            return Ok(None);
        };
        if position == 0 {
            return Ok(Some(self.event.clone()));
        }
        let mut result = self.event.clone();
        result.time = if let (Some(start), Some(tz)) = (self.start, self.tz) {
            let local = day.and_time(start.with_timezone(&tz).time());
            let actual = match tz.from_local_datetime(&local) {
                LocalResult::None => return Ok(None), // skipped slot still consumes COUNT
                LocalResult::Single(one) => one.with_timezone(&Utc),
                LocalResult::Ambiguous(a, b) => a.with_timezone(&Utc).min(b.with_timezone(&Utc)),
            };
            // A start at/after the exclusive query end needs no representable end.
            if upper.is_some_and(|limit| actual >= limit) {
                return Ok(None);
            }
            if matches!(self.event.time, EventTime::Instant { .. }) {
                if !(1..=9999).contains(&actual.year()) {
                    return Err("recurrence_out_of_range");
                }
                result.time = EventTime::Instant {
                    at: dates::utc(actual),
                    time_zone: tz.name().to_owned(),
                };
                return Ok(Some(result));
            }
            let end = actual
                .checked_add_signed(self.duration)
                .ok_or("recurrence_out_of_range")?;
            if !(1..=9999).contains(&actual.year()) || !(1..=9999).contains(&end.year()) {
                return Err("recurrence_out_of_range");
            }
            EventTime::Timed {
                start_at: dates::utc(actual),
                end_at: dates::utc(end),
                time_zone: tz.name().to_owned(),
            }
        } else if matches!(self.event.time, EventTime::Date { .. }) {
            EventTime::Date {
                date: day.to_string(),
            }
        } else {
            let end = day
                .checked_add_signed(self.duration)
                .filter(|d| d.year() <= 9999)
                .ok_or("recurrence_out_of_range")?;
            EventTime::AllDay {
                start_date: day.to_string(),
                end_date: end.to_string(),
            }
        };
        Ok(Some(result))
    }
}
