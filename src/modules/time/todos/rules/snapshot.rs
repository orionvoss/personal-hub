//! Canonical deadline/plan values and stored todo invariants.
use super::super::model::{Deadline, Plan, Todo};
use crate::{core::identity::valid_id, modules::time::dates};

impl Deadline {
    pub(crate) fn normalize(&mut self) -> Result<(), &'static str> {
        match self {
            Self::Date { date } => {
                dates::date(date)?;
            }
            Self::Instant { at, time_zone } => {
                dates::zone(time_zone)?;
                *at = dates::utc(dates::instant(at)?);
            }
        }
        Ok(())
    }
    pub(crate) fn valid(&self) -> bool {
        let mut copy = self.clone();
        copy.normalize().is_ok() && copy == *self
    }
}

impl Plan {
    pub(crate) fn normalize(&mut self) -> Result<(), &'static str> {
        dates::timed_interval(&mut self.start_at, &mut self.end_at, &self.time_zone).map_err(|e| {
            if e == "invalid_event_interval" {
                "invalid_plan_interval"
            } else {
                e
            }
        })
    }
    pub(crate) fn valid(&self) -> bool {
        let mut copy = self.clone();
        copy.normalize().is_ok() && copy == *self
    }
}
impl Todo {
    pub(crate) fn valid_recurrence(&self) -> bool {
        if self.skipped
            && (self.deleted
                || self.completed != Some(false)
                || self.completed_at.is_some()
                || self.source.is_none())
        {
            return false;
        }
        self.source.as_ref().is_none_or(|s| {
            valid_id(&s.series_id)
                && s.series_version > 0
                && dates::date(&s.nominal_date).is_ok()
                && self.id
                    == crate::modules::time::todo_series::occurrence_id(
                        &s.series_id,
                        &s.nominal_date,
                    )
        })
    }
    pub(crate) fn valid_execution(&self) -> bool {
        self.extra_plans.len() <= 31
            && (self.extra_plans.is_empty() || (!self.deleted && self.plan.is_some()))
            && self.extra_plans.iter().all(Plan::valid)
            && self.completed_at.as_ref().is_none_or(|at| {
                !self.deleted
                    && self.completed == Some(true)
                    && dates::instant(at).is_ok_and(|instant| dates::utc(instant) == *at)
            })
    }
}
