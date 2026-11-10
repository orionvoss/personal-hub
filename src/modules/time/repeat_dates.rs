//! Shared calendar-date arithmetic; no event or task authority lives here.
use super::dates;
use chrono::{Datelike, Days, NaiveDate};
use serde::{Deserialize, Serialize};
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
pub(crate) fn normalize(anchor: NaiveDate, rule: &mut Rule) -> Result<(), &'static str> {
    if !(1..=1000).contains(&rule.interval) {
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
        Ending::Until { date } if dates::date(date)? < anchor => {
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
    if let Ending::Until { date } = &rule.ending
        && day > dates::date(date).ok()?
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
