use super::model::{Event, EventData, EventTime, Mutation, Operation};
use crate::{
    core::identity::valid_id,
    modules::time::{dates, text::valid_title},
};

const DESCRIPTION_MAX_BYTES: usize = 8192;
const LOCATION_MAX_BYTES: usize = 1024;
pub(super) const RANGE_MAX_DAYS: i64 = 366;
impl EventTime {
    fn normalize(&mut self) -> Result<(), &'static str> {
        match self {
            Self::Timed {
                start_at,
                end_at,
                time_zone,
            } => {
                dates::zone(time_zone)?;
                let start = dates::instant(start_at)?;
                let end = dates::instant(end_at)?;
                if end <= start {
                    return Err("invalid_event_interval");
                }
                *start_at = dates::utc(start);
                *end_at = dates::utc(end);
            }
            Self::AllDay {
                start_date,
                end_date,
            } => {
                if dates::date(end_date)? <= dates::date(start_date)? {
                    return Err("invalid_event_interval");
                }
            }
        }
        Ok(())
    }
}
impl EventData {
    pub(crate) fn normalize(&mut self) -> Result<(), &'static str> {
        if !valid_title(&self.title) {
            return Err("invalid_event_title");
        }
        for (text, max) in [
            (&self.description, DESCRIPTION_MAX_BYTES),
            (&self.location, LOCATION_MAX_BYTES),
        ] {
            if text
                .as_ref()
                .is_some_and(|s| s.len() > max || s.contains('\0'))
            {
                return Err("invalid_event_text");
            }
        }
        self.time.normalize()
    }
    pub(crate) fn valid(&self) -> bool {
        let mut v = self.clone();
        v.normalize().is_ok() && v == *self
    }
}
impl Event {
    pub(crate) fn valid(&self) -> bool {
        valid_id(&self.id)
            && self.version > 0
            && if self.deleted {
                self.data.is_none()
            } else {
                self.data.as_ref().is_some_and(EventData::valid)
            }
    }
}
impl Mutation {
    pub(crate) fn normalize(&mut self) -> Result<(), &'static str> {
        if !valid_id(&self.request_id) || !valid_id(&self.event_id) || self.base_version < 0 {
            return Err("invalid_event_mutation");
        }
        match &mut self.operation {
            Operation::Create { data } => {
                if self.base_version != 0 {
                    return Err("invalid_event_mutation");
                }
                data.normalize()?;
            }
            Operation::Replace { data } => data.normalize()?,
            Operation::Delete {} => {}
        }
        Ok(())
    }
    pub(crate) fn apply(&self, current: Option<&Event>) -> Result<Event, &'static str> {
        if current.is_some_and(|e| e.deleted) {
            return Err("event_deleted");
        }
        if current.map_or(0, |e| e.version) != self.base_version
            || (current.is_none() && !matches!(self.operation, Operation::Create { .. }))
            || (current.is_some() && matches!(self.operation, Operation::Create { .. }))
        {
            return Err("version_conflict");
        }
        let version = self
            .base_version
            .checked_add(1)
            .ok_or("version_exhausted")?;
        let data = match &self.operation {
            Operation::Create { data } | Operation::Replace { data } => Some(data.clone()),
            Operation::Delete {} => None,
        };
        Ok(Event {
            id: self.event_id.clone(),
            version,
            deleted: data.is_none(),
            data,
        })
    }
}
