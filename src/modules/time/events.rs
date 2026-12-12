//! Calendar event authority, typed rules, commands, queries, and HTTP routes.
use crate::{
    core::{
        http::{ApiError, Reply, validate_query},
        identity::{self as auth, Credential, Device, Scope, valid_id},
        storage::Database,
        sync,
    },
    modules::time::{
        calendar::{self, Range},
        dates, valid_title,
    },
};
use axum::{
    Json, Router,
    extract::{
        Path, Query, RawQuery, State,
        rejection::{JsonRejection, PathRejection, QueryRejection},
    },
    http::HeaderMap,
    routing::{get, post},
};
use rusqlite::{OptionalExtension, Row, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Arc;

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum EventTime {
    Timed {
        start_at: String,
        end_at: String,
        time_zone: String,
    },
    Instant {
        at: String,
        time_zone: String,
    },
    Date {
        date: String,
    },
    AllDay {
        start_date: String,
        end_date: String,
    },
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct EventData {
    pub(crate) title: String,
    pub(crate) description: Option<String>,
    pub(crate) location: Option<String>,
    pub(crate) time: EventTime,
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Event {
    pub(crate) id: String,
    pub(crate) version: i64,
    pub(crate) deleted: bool,
    pub(crate) data: Option<EventData>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Mutation {
    pub(crate) request_id: String,
    pub(crate) event_id: String,
    pub(crate) base_version: i64,
    pub(crate) operation: Operation,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Operation {
    Create { data: EventData },
    Replace { data: EventData },
    Delete {},
}

pub(crate) fn sync_canonical(command: serde_json::Value) -> Result<String, ApiError> {
    let mut command: Mutation = serde_json::from_value(command)
        .map_err(|_| ApiError::bad_request("invalid_decision_command"))?;
    command.normalize().map_err(ApiError::bad_request)?;
    serde_json::to_string(&command).map_err(|_| ApiError::internal())
}
pub(crate) fn sync_command(
    tx: &Transaction<'_>,
    device: Device,
    command: serde_json::Value,
) -> Result<Reply, ApiError> {
    mutate(
        tx,
        device,
        serde_json::from_value(command)
            .map_err(|_| ApiError::bad_request("invalid_decision_command"))?,
    )
}

fn decode_sync_row(row: &Row<'_>) -> rusqlite::Result<serde_json::Value> {
    let encoded: Option<String> = row.get("event_data")?;
    let data = encoded
        .map(|s| serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery))
        .transpose()?;
    Ok(json!(Event {
        id: row.get("event_id")?,
        version: row.get("version")?,
        deleted: row.get("deleted")?,
        data,
    }))
}

fn local_candidate(base: &serde_json::Value, command: &serde_json::Value) -> serde_json::Value {
    let mut local = crate::core::sync::conflicts::base_candidate("event_id", base, command);
    let op = &command["operation"];
    match op["type"].as_str().unwrap_or("") {
        "put" | "replace" | "create" => local["data"] = op["data"].clone(),
        "delete" => {
            local["deleted"] = json!(true);
            local["data"] = serde_json::Value::Null;
        }
        _ => return crate::core::sync::conflicts::explicit_candidate(base, op),
    }
    local
}

pub(crate) const SYNC_ENTITY: crate::core::sync::EntityAdapter = crate::core::sync::EntityAdapter {
    entity_type: "event",
    scope: Scope::Time,
    min_schema: 6,
    sync_id_column: "event_id",
    command_id_field: "event_id",
    request_table: "event_requests",
    sync_columns: &[(6, "event_id"), (6, "event_data")],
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

fn search_project(
    _: &rusqlite::Connection,
    id: String,
    _: String,
    encoded: String,
) -> Result<crate::core::search::Item, ApiError> {
    let data: serde_json::Value =
        serde_json::from_str(&encoded).map_err(|_| ApiError::internal())?;
    let title = crate::core::search::text(&data, "title").into();
    let detail = crate::core::search::join(&[
        crate::core::search::text(&data["time"], "start_at"),
        crate::core::search::text(&data["time"], "start_date"),
        crate::core::search::text(&data["time"], "at"),
        crate::core::search::text(&data["time"], "date"),
        crate::core::search::text(&data, "location"),
        &crate::core::search::excerpt(crate::core::search::text(&data, "description")),
    ]);
    let href = format!("/calendar?open=event&id={id}");
    Ok(crate::core::search::Item {
        kind: "event",
        id,
        title,
        detail,
        href,
    })
}

pub(crate) const SEARCH_SOURCE: crate::core::search::SearchSource =
    crate::core::search::SearchSource {
        kind: "event",
        scope: Scope::Time,
        exact_sql: "SELECT id,'event',data FROM events WHERE deleted=0 AND id=?1 AND (?2='' OR instr(lower(json_extract(data,'$.title')||' '||coalesce(json_extract(data,'$.description'),'')||' '||coalesce(json_extract(data,'$.location'),'')),?2)>0) ORDER BY id COLLATE BINARY LIMIT ?3",
        list_sql: "SELECT id,'event',data FROM events WHERE deleted=0 AND ?1 IS NULL AND (?2='' OR instr(lower(json_extract(data,'$.title')||' '||coalesce(json_extract(data,'$.description'),'')||' '||coalesce(json_extract(data,'$.location'),'')),?2)>0) ORDER BY id COLLATE BINARY LIMIT ?3",
        project: search_project,
    };

const DESCRIPTION_MAX_BYTES: usize = 8192;
const LOCATION_MAX_BYTES: usize = 1024;
impl EventTime {
    fn normalize(&mut self) -> Result<(), &'static str> {
        match self {
            Self::Timed {
                start_at,
                end_at,
                time_zone,
            } => {
                dates::timed_interval(start_at, end_at, time_zone)?;
            }
            Self::Instant { at, time_zone } => {
                dates::zone(time_zone)?;
                *at = dates::utc(dates::instant(at)?);
            }
            Self::Date { date } => {
                dates::date(date)?;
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
    pub(crate) fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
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

fn mutate(tx: &Transaction<'_>, device: Device, mut request: Mutation) -> Result<Reply, ApiError> {
    device.sync_scope.check(Scope::Time)?;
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
    crate::core::sync::conflicts::capture(tx, &device.device_id, &SYNC_ENTITY, &canonical, &reply)?;
    tx.execute("INSERT INTO event_requests(device_id,request_id,request_json,response_status,response_json) VALUES(?1,?2,?3,?4,?5)",
        (&device.device_id,&request.request_id,canonical,reply.status.as_u16(),reply.body.to_string()))?;
    Ok(reply)
}

fn read(tx: &Transaction<'_>, id: &str) -> Result<Reply, ApiError> {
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

pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/events", get(list_handler).post(create_handler))
        .route(
            "/events/{id}",
            get(read_handler)
                .put(replace_handler)
                .delete(delete_handler),
        )
        .route("/calendar/resolve-time", post(resolve_handler))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    request_id: String,
    id: String,
    base_version: i64,
    data: EventData,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Replace {
    request_id: String,
    base_version: i64,
    data: EventData,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Delete {
    request_id: String,
    base_version: i64,
}
async fn create_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<Create>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Time)?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                event_id: r.id,
                base_version: r.base_version,
                operation: Operation::Create { data: r.data },
            },
        )
    })
    .await
}
async fn replace_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<Replace>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Time)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_event_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                event_id: id,
                base_version: r.base_version,
                operation: Operation::Replace { data: r.data },
            },
        )
    })
    .await
}
async fn delete_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<Delete>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Time)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_event_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                event_id: id,
                base_version: r.base_version,
                operation: Operation::Delete {},
            },
        )
    })
    .await
}
async fn read_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized_read(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Time)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_event_id"))?;
        read(tx, &id)
    })
    .await
}
async fn list_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
    query: Result<Query<Range>, QueryRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized_read(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Time)?;
        validate_query(raw.as_deref()).map_err(ApiError::bad_request)?;
        let Query(r) = query.map_err(|_| ApiError::bad_request("invalid_query"))?;
        calendar::list(tx, r)
    })
    .await
}
async fn resolve_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<dates::Resolve>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized(db, credential, move |_, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Time)?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        let candidates = dates::resolve(&r).map_err(ApiError::bad_request)?;
        Ok(Reply::ok(json!({"candidates":candidates})))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn event_snapshot_and_mutations_validate_full_types_and_preserve_text() {
        let mut data:EventData=serde_json::from_value(json!({"title":"  e\u{301} 🦀\n","description":null,"location":"","time":{"type":"timed","start_at":"2026-12-31T23:30:00+08:00","end_at":"2027-01-01T00:30:00+08:00","time_zone":"Asia/Hong_Kong"}})).unwrap();
        data.normalize().unwrap();
        assert!(data.valid());
        assert_eq!(data.title, "  e\u{301} 🦀\n");
        let create = Mutation {
            request_id: "first".into(),
            event_id: "id".into(),
            base_version: 0,
            operation: Operation::Create { data },
        };
        let old = create.apply(None).unwrap();
        let data:EventData=serde_json::from_value(json!({"title":"new","time":{"type":"all_day","start_date":"2024-02-29","end_date":"2024-03-02"}})).unwrap();
        let replace = Mutation {
            request_id: "next".into(),
            event_id: "id".into(),
            base_version: 1,
            operation: Operation::Replace { data },
        };
        let new = replace.apply(Some(&old)).unwrap();
        assert!(new.valid());
        assert_eq!(new.version, 2);
        let deletion = Mutation {
            request_id: "delete".into(),
            event_id: "id".into(),
            base_version: 2,
            operation: Operation::Delete {},
        };
        let gone = deletion.apply(Some(&new)).unwrap();
        assert!(gone.valid());
        assert!(gone.data.is_none());
        assert_eq!(create.apply(Some(&gone)).err(), Some("event_deleted"));
        for time in [
            json!({"type":"all_day","start_date":"2026-10-24","end_date":"2026-10-25","time_zone":"UTC"}),
            json!({"type":"timed","start_at":"2026-10-24T00:00:00Z","end_at":"2026-10-24T01:00:00Z","time_zone":"UTC","start_date":"2026-10-24"}),
        ] {
            assert!(
                serde_json::from_value::<EventData>(json!({"title":"valid","time":time})).is_err()
            );
        }
    }
}
