//! Schedule-specific IANA resolution, query midnights, and recurrence date math; re-exports core date primitives.
pub(crate) use crate::core::dates::{date, instant, utc, valid_local_shape, zone};
use chrono::{Datelike, Days, LocalResult, NaiveDate, NaiveDateTime, SecondsFormat, TimeZone, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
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

// Shared calendar-date recurrence arithmetic; no event or task authority lives here.
pub(crate) const MAX_POSITION: u32 = 4_000_000;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Frequency {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Ending {
    Never {},
    Count { count: u32 },
    Until { date: String },
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Rule {
    pub(crate) frequency: Frequency,
    pub(crate) interval: u32,
    pub(crate) weekdays: Vec<u32>,
    pub(crate) ending: Ending,
}
pub(crate) const MAX_NEW_INTERVAL: u32 = 11;
pub(crate) const MAX_STORED_INTERVAL: u32 = 1000;

impl Rule {
    pub(crate) fn validate_write_interval(&self, prior: Option<&Self>) -> Result<(), &'static str> {
        if self.interval > MAX_NEW_INTERVAL
            && !prior.is_some_and(|old| old.interval == self.interval)
        {
            return Err("invalid_recurrence_interval");
        }
        Ok(())
    }
}

pub(crate) fn normalize(anchor: NaiveDate, rule: &mut Rule) -> Result<(), &'static str> {
    if !(1..=MAX_STORED_INTERVAL).contains(&rule.interval) {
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
        if !rule
            .weekdays
            .contains(&anchor.weekday().number_from_monday())
        {
            return Err("recurrence_start_weekday_required");
        }
    } else if !rule.weekdays.is_empty() {
        return Err("invalid_recurrence_weekdays");
    }
    match &rule.ending {
        Ending::Count { count } if !(1..=1_000_000).contains(count) => {
            return Err("invalid_recurrence_count");
        }
        Ending::Until { date: until } if date(until)? < anchor => {
            return Err("invalid_recurrence_until");
        }
        _ => {}
    }
    Ok(())
}
pub(crate) fn nominal(anchor: NaiveDate, rule: &Rule, position: u32) -> Option<NaiveDate> {
    if position >= MAX_POSITION || matches!(rule.ending, Ending::Count{count} if position>=count) {
        return None;
    }
    let n = u64::from(position);
    let interval = u64::from(rule.interval);
    let day = match rule.frequency {
        Frequency::Daily => anchor.checked_add_days(Days::new(n * interval))?,
        Frequency::Weekly => {
            let weekday = anchor.weekday().number_from_monday();
            let first: Vec<_> = rule
                .weekdays
                .iter()
                .filter(|d| **d >= weekday)
                .copied()
                .collect();
            let offset = if n < first.len() as u64 {
                u64::from(first[n as usize] - weekday)
            } else {
                let n = n - first.len() as u64;
                let len = rule.weekdays.len() as u64;
                if len == 0 {
                    return None;
                }
                (n / len + 1) * interval * 7 + u64::from(rule.weekdays[(n % len) as usize])
                    - u64::from(weekday)
            };
            anchor.checked_add_days(Days::new(offset))?
        }
        Frequency::Monthly => {
            let month = u64::try_from(anchor.year() - 1).ok()? * 12
                + u64::from(anchor.month0())
                + n * interval;
            clamped(
                i32::try_from(month / 12 + 1).ok()?,
                (month % 12 + 1) as u32,
                anchor.day(),
            )?
        }
        Frequency::Yearly => clamped(
            i32::try_from(u64::try_from(anchor.year()).ok()? + n * interval).ok()?,
            anchor.month(),
            anchor.day(),
        )?,
    };
    if !(1..=9999).contains(&day.year()) {
        return None;
    }
    if let Ending::Until { date: until } = &rule.ending
        && day > date(until).ok()?
    {
        return None;
    }
    Some(day)
}
pub(crate) fn seek(anchor: NaiveDate, rule: &Rule, lower: NaiveDate) -> u32 {
    let (mut lo, mut hi) = (0, MAX_POSITION);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if nominal(anchor, rule, mid).is_some_and(|d| d < lower) {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}
fn clamped(year: i32, month: u32, day: u32) -> Option<NaiveDate> {
    if !(1..=9999).contains(&year) {
        return None;
    }
    (1..=day)
        .rev()
        .find_map(|d| NaiveDate::from_ymd_opt(year, month, d))
}

#[cfg(test)]
mod tests {
    use super as dates;
    use chrono::NaiveDate;

    #[test]
    fn local_resolution_exposes_both_folds_and_rejects_dst_gap() {
        for (local, tz) in [
            ("0001-01-01T00:00", "Asia/Tokyo"),
            ("9999-12-31T23:59", "America/New_York"),
        ] {
            assert!(
                dates::resolve(&dates::Resolve {
                    local: local.into(),
                    time_zone: tz.into()
                })
                .is_err()
            );
        }
        let resolve = |s: &str| {
            dates::resolve(&dates::Resolve {
                local: s.into(),
                time_zone: "America/New_York".into(),
            })
        };
        assert_eq!(
            resolve("2026-03-08T02:30").err(),
            Some("nonexistent_local_time")
        );
        let fold = resolve("2026-11-01T01:30").unwrap();
        assert_eq!(fold.len(), 2);
        assert_eq!(fold[0].instant, "2026-11-01T05:30:00.000000000Z");
        assert_eq!(fold[1].instant, "2026-11-01T06:30:00.000000000Z");
        assert!(fold[0].offset_time.ends_with("-04:00"));
        assert!(fold[1].offset_time.ends_with("-05:00"));
        assert_eq!(resolve("2026-03-08T03:30").unwrap().len(), 1);
        assert!(
            dates::resolve(&dates::Resolve {
                local: "2026-10-24T09:00".into(),
                time_zone: "Invalid/Zone".into()
            })
            .is_err()
        );
    }
    #[test]
    fn query_midnights_follow_iana_dst_and_reject_ambiguous_or_skipped_boundaries() {
        let tz = dates::zone("America/New_York").unwrap();
        let a = dates::instant(&dates::midnight(dates::date("2026-03-08").unwrap(), tz).unwrap())
            .unwrap();
        let b = dates::instant(&dates::midnight(dates::date("2026-03-09").unwrap(), tz).unwrap())
            .unwrap();
        assert_eq!((b - a).num_hours(), 23);
        let tz = dates::zone("Pacific/Apia").unwrap();
        assert_eq!(
            dates::midnight(NaiveDate::from_ymd_opt(2011, 12, 30).unwrap(), tz).err(),
            Some("ambiguous_range_boundary")
        );
    }
}
