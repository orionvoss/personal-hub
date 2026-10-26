//! Date arithmetic and IANA rules never use the server's local timezone.
use chrono::{
    DateTime, Datelike, LocalResult, NaiveDate, NaiveDateTime, SecondsFormat, TimeZone, Utc,
};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
pub(crate) fn date(value: &str) -> Result<NaiveDate, &'static str> {
    let date = NaiveDate::parse_from_str(value, "%Y-%m-%d").map_err(|_| "invalid_date")?;
    if value.len() != 10 || date.year() < 1 || date.format("%Y-%m-%d").to_string() != value {
        return Err("invalid_date");
    }
    Ok(date)
}
pub(crate) fn zone(value: &str) -> Result<Tz, &'static str> {
    value.parse().map_err(|_| "unknown_time_zone")
}
pub(crate) fn utc(value: DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::Nanos, true)
}
pub(crate) fn instant(value: &str) -> Result<DateTime<Utc>, &'static str> {
    let local = value
        .strip_suffix('Z')
        .or_else(|| {
            let at = value.len().checked_sub(6)?;
            let offset = value.get(at..)?;
            if (offset.starts_with('+') || offset.starts_with('-'))
                && offset.as_bytes().get(3) == Some(&b':')
                && offset != "-00:00"
            {
                value.get(..at)
            } else {
                None
            }
        })
        .ok_or("invalid_instant")?;
    valid_local_shape(local)?;
    let parsed = DateTime::parse_from_rfc3339(value)
        .map_err(|_| "invalid_instant")?
        .with_timezone(&Utc);
    if !(1..=9999).contains(&parsed.year()) || parsed.timestamp_subsec_nanos() >= 1_000_000_000 {
        return Err("invalid_instant");
    }
    Ok(parsed)
}
fn valid_local_shape(value: &str) -> Result<(), &'static str> {
    if value.len() < 19 || value.as_bytes().get(10) != Some(&b'T') {
        return Err("invalid_local_time");
    }
    date(value.get(..10).ok_or("invalid_local_time")?)?;
    let tail = value.get(19..).ok_or("invalid_local_time")?;
    if !tail.is_empty()
        && (tail.len() < 2
            || tail.len() > 10
            || !tail.starts_with('.')
            || !tail.as_bytes()[1..].iter().all(u8::is_ascii_digit))
    {
        return Err("invalid_local_time");
    }
    Ok(())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Resolve {
    pub(crate) local: String,
    pub(crate) time_zone: String,
}
#[derive(Serialize)]
pub(crate) struct Candidate {
    pub(crate) instant: String,
    pub(crate) offset_time: String,
}
pub(crate) fn resolve(request: &Resolve) -> Result<Vec<Candidate>, &'static str> {
    let tz = zone(&request.time_zone)?;
    let local = if request.local.len() == 16 {
        format!("{}:00", request.local)
    } else {
        request.local.clone()
    };
    valid_local_shape(&local)?;
    let local = NaiveDateTime::parse_from_str(&local, "%Y-%m-%dT%H:%M:%S%.f")
        .map_err(|_| "invalid_local_time")?;
    if local.and_utc().timestamp_subsec_nanos() >= 1_000_000_000 {
        return Err("invalid_local_time");
    }
    let values = match tz.from_local_datetime(&local) {
        LocalResult::None => return Err("nonexistent_local_time"),
        LocalResult::Single(one) => vec![one],
        LocalResult::Ambiguous(a, b) => vec![a, b],
    };
    let mut candidates = Vec::with_capacity(values.len());
    for time in values {
        let instant = time.with_timezone(&Utc);
        if !(1..=9999).contains(&instant.year()) {
            return Err("invalid_local_time");
        }
        candidates.push(Candidate {
            instant: utc(instant),
            offset_time: time.to_rfc3339_opts(SecondsFormat::Nanos, false),
        });
    }
    candidates.sort_by(|a, b| a.instant.cmp(&b.instant));
    Ok(candidates)
}
// The same UTC interval contract for single events and todo plans; no recurrence limits.
pub(crate) fn timed_interval(
    start_at: &mut String,
    end_at: &mut String,
    time_zone: &str,
) -> Result<(), &'static str> {
    zone(time_zone)?;
    let start = instant(start_at)?;
    let end = instant(end_at)?;
    if end <= start {
        return Err("invalid_event_interval");
    }
    *start_at = utc(start);
    *end_at = utc(end);
    Ok(())
}
pub(crate) fn midnight(day: NaiveDate, tz: Tz) -> Result<String, &'static str> {
    let time = tz
        .from_local_datetime(&day.and_hms_opt(0, 0, 0).ok_or("invalid_date")?)
        .single()
        .ok_or("ambiguous_range_boundary")?
        .with_timezone(&Utc);
    if !(1..=9999).contains(&time.year()) {
        return Err("invalid_date_range");
    }
    Ok(utc(time))
}

#[cfg(test)]
mod tests;
