use super::{model::*, schedule::Schedule};
use crate::{core::identity::valid_id, modules::time::events::EventData};
pub(super) const MAX_EXCEPTIONS: usize = 256;
pub(super) const MAX_BYTES: usize = 262_144;
pub(super) const MAX_POSITION: u32 = 4_000_000;

pub(super) fn normalize(event: &mut EventData, rule: &mut Rule) -> Result<(), &'static str> {
    event.normalize()?;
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
        Ending::Until { date } if crate::modules::time::dates::date(date)? < schedule.anchor() => {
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
