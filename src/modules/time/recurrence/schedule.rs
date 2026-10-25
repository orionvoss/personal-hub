//! Direct slot arithmetic and logarithmic window seeking, never scanning from DTSTART.
use super::{
    model::{Ending, Frequency, Rule},
    rules::MAX_POSITION,
};
use crate::modules::time::{
    dates,
    events::{EventData, EventTime},
};
use chrono::{DateTime, Datelike, Days, Duration, LocalResult, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;

pub(super) struct Schedule<'a> {
    event: &'a EventData,
    rule: &'a Rule,
    anchor: NaiveDate,
    start: Option<DateTime<Utc>>,
    tz: Option<Tz>,
    duration: Duration,
}
impl<'a> Schedule<'a> {
    pub(super) fn new(event: &'a EventData, rule: &'a Rule) -> Result<Self, &'static str> {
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
            || duration <= Duration::zero()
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
    pub(super) fn anchor(&self) -> NaiveDate {
        self.anchor
    }
    pub(super) fn weekday(&self) -> u32 {
        self.anchor.weekday().number_from_monday()
    }
    pub(super) fn lookback_days(&self) -> i64 {
        self.duration.num_days() + 3
    }
    pub(super) fn nominal(&self, position: u32) -> Option<NaiveDate> {
        if position >= MAX_POSITION
            || matches!(self.rule.ending, Ending::Count{count} if position>=count)
        {
            return None;
        }
        let n = u64::from(position);
        let interval = u64::from(self.rule.interval);
        let day = match self.rule.frequency {
            Frequency::Daily => self.anchor.checked_add_days(Days::new(n * interval))?,
            Frequency::Weekly => {
                let first: Vec<_> = self
                    .rule
                    .weekdays
                    .iter()
                    .filter(|d| **d >= self.weekday())
                    .copied()
                    .collect();
                let offset = if n < first.len() as u64 {
                    u64::from(first[n as usize] - self.weekday())
                } else {
                    let n = n - first.len() as u64;
                    let len = self.rule.weekdays.len() as u64;
                    if len == 0 {
                        return None;
                    }
                    (n / len + 1) * interval * 7 + u64::from(self.rule.weekdays[(n % len) as usize])
                        - u64::from(self.weekday())
                };
                self.anchor.checked_add_days(Days::new(offset))?
            }
            Frequency::Monthly => {
                let month = u64::try_from(self.anchor.year() - 1).ok()? * 12
                    + u64::from(self.anchor.month0())
                    + n * interval;
                let year = i32::try_from(month / 12 + 1).ok()?;
                clamped(year, (month % 12 + 1) as u32, self.anchor.day())?
            }
            Frequency::Yearly => {
                let year =
                    i32::try_from(u64::try_from(self.anchor.year()).ok()? + n * interval).ok()?;
                clamped(year, self.anchor.month(), self.anchor.day())?
            }
        };
        if !(1..=9999).contains(&day.year()) {
            return None;
        }
        if let Ending::Until { date } = &self.rule.ending
            && day > dates::date(date).ok()?
        {
            return None;
        }
        Some(day)
    }
    pub(super) fn seek(&self, lower: NaiveDate) -> u32 {
        let (mut lo, mut hi) = (0, MAX_POSITION);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.nominal(mid).is_some_and(|d| d < lower) {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }
    pub(super) fn event(&self, position: u32) -> Result<Option<EventData>, &'static str> {
        self.event_before(position, None)
    }
    pub(super) fn event_before(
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
fn clamped(year: i32, month: u32, day: u32) -> Option<NaiveDate> {
    if !(1..=9999).contains(&year) {
        return None;
    }
    (1..=day)
        .rev()
        .find_map(|d| NaiveDate::from_ymd_opt(year, month, d))
}
