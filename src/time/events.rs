//! Single calendar events; events is the sole authoritative current state.
pub mod http;
use super::{dates, valid_title};
use crate::{
    auth::{Device, valid_id},
    http::{ApiError, Reply},
};
use rusqlite::{OptionalExtension, Row, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::json;
pub const DESCRIPTION_MAX_BYTES: usize = 8192;
pub const LOCATION_MAX_BYTES: usize = 1024;
pub const RANGE_MAX_DAYS: i64 = 366;
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum EventTime {
    Timed {
        start_at: String,
        end_at: String,
        time_zone: String,
    },
    AllDay {
        start_date: String,
        end_date: String,
    },
}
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
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EventData {
    pub title: String,
    pub description: Option<String>,
    pub location: Option<String>,
    pub time: EventTime,
}
impl EventData {
    pub fn normalize(&mut self) -> Result<(), &'static str> {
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
    pub fn valid(&self) -> bool {
        let mut v = self.clone();
        v.normalize().is_ok() && v == *self
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub id: String,
    pub version: i64,
    pub deleted: bool,
    pub data: Option<EventData>,
}
impl Event {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let encoded: Option<String> = row.get(3)?;
        let data = encoded
            .map(|s| {
                serde_json::from_str(&s).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        3,
                        rusqlite::types::Type::Text,
                        Box::new(e),
                    )
                })
            })
            .transpose()?;
        Ok(Self {
            id: row.get(0)?,
            version: row.get(1)?,
            deleted: row.get(2)?,
            data,
        })
    }
    pub fn valid(&self) -> bool {
        valid_id(&self.id)
            && self.version > 0
            && if self.deleted {
                self.data.is_none()
            } else {
                self.data.as_ref().is_some_and(EventData::valid)
            }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mutation {
    pub request_id: String,
    pub event_id: String,
    pub base_version: i64,
    pub operation: Operation,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    Create { data: EventData },
    Replace { data: EventData },
    Delete {},
}
impl Mutation {
    pub fn normalize(&mut self) -> Result<(), &'static str> {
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
    pub fn apply(&self, current: Option<&Event>) -> Result<Event, &'static str> {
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
pub fn mutate(
    tx: &Transaction<'_>,
    device: Device,
    mut request: Mutation,
) -> Result<Reply, ApiError> {
    if device.baseline_required {
        return Err(ApiError::conflict("baseline_required"));
    }
    request.normalize().map_err(ApiError::bad_request)?;
    let canonical = serde_json::to_string(&request).map_err(|_| ApiError::internal())?;
    let cached=tx.query_row("SELECT request_json,response_status,response_json FROM event_requests WHERE device_id=?1 AND request_id=?2",
        (&device.device_id,&request.request_id),|r|Ok((r.get::<_,String>(0)?,r.get::<_,u16>(1)?,r.get::<_,String>(2)?))).optional()?;
    if let Some((prior, status, body)) = cached {
        if prior != canonical {
            return Err(ApiError::conflict("idempotency_key_reused"));
        }
        return Reply::from_cached(status, &body);
    }
    let current = tx
        .query_row(
            "SELECT id,version,deleted,data FROM events WHERE id=?1",
            [&request.event_id],
            Event::from_row,
        )
        .optional()?;
    let reply = match request.apply(current.as_ref()) {
        Ok(event) => {
            let data = event
                .data
                .as_ref()
                .map(serde_json::to_string)
                .transpose()
                .map_err(|_| ApiError::internal())?;
            tx.execute("INSERT INTO events(id,version,deleted,data) VALUES(?1,?2,?3,?4) ON CONFLICT(id) DO UPDATE SET version=excluded.version,deleted=excluded.deleted,data=excluded.data",
                (&event.id,event.version,event.deleted,&data))?;
            tx.execute("INSERT INTO sync_changes(entity_type,event_id,version,deleted,event_data,device_id) VALUES('event',?1,?2,?3,?4,?5)",
                (&event.id,event.version,event.deleted,&data,&device.device_id))?;
            Reply::ok(json!({"event":event,"sequence":tx.last_insert_rowid()}))
        }
        Err("version_exhausted") => return Err(ApiError::conflict("version_exhausted")),
        Err(code) => Reply::conflict(json!({"error":code,"current":current})),
    };
    tx.execute("INSERT INTO event_requests(device_id,request_id,request_json,response_status,response_json) VALUES(?1,?2,?3,?4,?5)",
        (&device.device_id,&request.request_id,canonical,reply.status.as_u16(),reply.body.to_string()))?;
    Ok(reply)
}
pub fn read(tx: &Transaction<'_>, id: &str) -> Result<Reply, ApiError> {
    if !valid_id(id) {
        return Err(ApiError::bad_request("invalid_event_id"));
    }
    let event = tx
        .query_row(
            "SELECT id,version,deleted,data FROM events WHERE id=?1 AND deleted=0",
            [id],
            Event::from_row,
        )
        .optional()?
        .ok_or_else(|| ApiError::not_found("event_not_found"))?;
    Ok(Reply::ok(json!({"event":event})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Range {
    pub start_date: String,
    pub end_date: String,
    pub time_zone: String,
}
pub fn list(tx: &Transaction<'_>, range: Range) -> Result<Reply, ApiError> {
    let start = dates::date(&range.start_date).map_err(ApiError::bad_request)?;
    let end = dates::date(&range.end_date).map_err(ApiError::bad_request)?;
    if !(1..=RANGE_MAX_DAYS).contains(&(end - start).num_days()) {
        return Err(ApiError::bad_request("invalid_date_range"));
    }
    let tz = dates::zone(&range.time_zone).map_err(ApiError::bad_request)?;
    let from = dates::midnight(start, tz).map_err(ApiError::bad_request)?;
    let until = dates::midnight(end, tz).map_err(ApiError::bad_request)?;
    let events=tx.prepare("SELECT id,version,deleted,data FROM events WHERE deleted=0 AND (
        (json_extract(data,'$.time.type')='timed' AND json_extract(data,'$.time.start_at')<?2 AND json_extract(data,'$.time.end_at')>?1)
        OR (json_extract(data,'$.time.type')='all_day' AND json_extract(data,'$.time.start_date')<?4 AND json_extract(data,'$.time.end_date')>?3))
        ORDER BY CASE json_extract(data,'$.time.type') WHEN 'all_day' THEN 0 ELSE 1 END,
        coalesce(json_extract(data,'$.time.start_date'),json_extract(data,'$.time.start_at')) COLLATE BINARY,id COLLATE BINARY")?
        .query_map((&from,&until,&range.start_date,&range.end_date),Event::from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Reply::ok(
        json!({"events":events,"start_date":range.start_date,"end_date":range.end_date,"time_zone":range.time_zone}),
    ))
}
