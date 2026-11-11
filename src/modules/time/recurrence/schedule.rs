//! Direct slot arithmetic and logarithmic window seeking, never scanning from DTSTART.
use super::model::Rule;
use crate::modules::time::{
    dates,
    events::{EventData, EventTime},
};
use chrono::{DateTime, Datelike, Duration, LocalResult, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;

#[cfg(test)]
std::thread_local! {
    static CONSTRUCTIONS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(super) fn take_construction_count() -> u64 {
    CONSTRUCTIONS.with(|count| count.replace(0))
}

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
        crate::modules::time::repeat_dates::nominal(self.anchor, self.rule, position)
    }
    pub(super) fn seek(&self, lower: NaiveDate) -> u32 {
        crate::modules::time::repeat_dates::seek(self.anchor, self.rule, lower)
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
