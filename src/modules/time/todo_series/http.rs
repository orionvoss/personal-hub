//! Todo-series HTTP routes, commands, and read/occurrence queries.
use super::{Action, Mutation, Operation, SeriesData, TodoSeries, occurrence_id};
use crate::{
    core::{
        http::{ApiError, Reply},
        identity::{self as auth, Credential, Device, Scope, valid_id},
        storage::Database,
        sync,
    },
    modules::time::{Search, dates, relations, todos::Todo},
};
use axum::{
    Json, Router,
    extract::{
        Path, Query, State,
        rejection::{JsonRejection, PathRejection, QueryRejection},
    },
    http::HeaderMap,
    routing::{get, post},
};
use rusqlite::{Connection, OptionalExtension, Row, Transaction};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeSet, sync::Arc};

pub(crate) const LIST_SQL: &str = "SELECT id,version,deleted,data FROM todo_series WHERE deleted=0 AND id>?1 COLLATE BINARY AND instr(lower(json_extract(data,'$.title')),?2)>0 ORDER BY id COLLATE BINARY LIMIT ?3";

pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/todo-series", get(list_handler).post(create_handler))
        .route("/todo-series/occurrences", get(occurrences_handler))
        .route(
            "/todo-series/{id}",
            get(read_handler)
                .put(replace_handler)
                .delete(delete_handler),
        )
        .route("/todo-series/{id}/end", post(end_handler))
        .route(
            "/todo-series/{id}/occurrences/{date}/materialize",
            post(materialize_handler),
        )
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    request_id: String,
    id: String,
    base_version: i64,
    data: SeriesData,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Replace {
    request_id: String,
    base_version: i64,
    data: SeriesData,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Delete {
    request_id: String,
    base_version: i64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct End {
    request_id: String,
    base_version: i64,
    date: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Materialize {
    request_id: String,
    series_version: i64,
    action: Action,
    completed_at: Option<String>,
}
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct List {
    after: Option<String>,
    limit: Option<u16>,
    q: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Range {
    pub(crate) start_date: String,
    pub(crate) end_date: String,
    pub(crate) q: Option<String>,
    pub(crate) project_id: Option<String>,
    pub(crate) parent_id: Option<String>,
}
impl Range {
    pub(crate) fn bounds(&self) -> Result<(chrono::NaiveDate, chrono::NaiveDate), ApiError> {
        let start = dates::date(&self.start_date).map_err(ApiError::bad_request)?;
        let end = dates::date(&self.end_date).map_err(ApiError::bad_request)?;
        if !(1..=366).contains(&(end - start).num_days())
            || self.project_id.as_deref().is_some_and(|id| !valid_id(id))
            || self.parent_id.as_deref().is_some_and(|id| !valid_id(id))
        {
            return Err(ApiError::bad_request("invalid_date_range"));
        }
        Ok((start, end))
    }
}

async fn create_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    body: Result<Json<Create>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    auth::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Time)?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                todo_series_id: r.id,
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
    let cred = Credential::from_headers(&headers)?;
    auth::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Time)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_series_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                todo_series_id: id,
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
    let cred = Credential::from_headers(&headers)?;
    auth::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Time)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_series_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                todo_series_id: id,
                base_version: r.base_version,
                operation: Operation::Delete {},
            },
        )
    })
    .await
}
async fn end_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Json<End>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    auth::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Time)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_series_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                todo_series_id: id,
                base_version: r.base_version,
                operation: Operation::End { date: r.date },
            },
        )
    })
    .await
}
async fn materialize_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    path: Result<Path<(String, String)>, PathRejection>,
    body: Result<Json<Materialize>, JsonRejection>,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    auth::authorized(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Time)?;
        let Path((id, date)) = path.map_err(|_| ApiError::bad_request("invalid_todo_series_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                todo_series_id: id,
                base_version: r.series_version,
                operation: Operation::Materialize {
                    date,
                    action: r.action,
                    completed_at: r.completed_at,
                },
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
    let cred = Credential::from_headers(&headers)?;
    auth::authorized_read(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Time)?;
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_todo_series_id"))?;
        read(tx, &id)
    })
    .await
}
async fn list_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    q: Result<Query<List>, QueryRejection>,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    auth::authorized_read(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Time)?;
        let Query(q) = q.map_err(|_| ApiError::bad_request("invalid_query"))?;
        list(tx, q)
    })
    .await
}
async fn occurrences_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    q: Result<Query<Range>, QueryRejection>,
) -> Result<Reply, ApiError> {
    let cred = Credential::from_headers(&headers)?;
    auth::authorized_read(db, cred, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        device.sync_scope.check(Scope::Time)?;
        let Query(q) = q.map_err(|_| ApiError::bad_request("invalid_query"))?;
        range(tx, q)
    })
    .await
}

pub(super) fn mutate(
    tx: &Transaction<'_>,
    device: Device,
    mut request: Mutation,
) -> Result<Reply, ApiError> {
    device.sync_scope.check(Scope::Time)?;
    if device.baseline_required {
        return Err(ApiError::conflict("baseline_required"));
    }
    request.normalize().map_err(ApiError::bad_request)?;
    let canonical = serde_json::to_string(&request).map_err(|_| ApiError::internal())?;
    let prior=tx.query_row("SELECT request_json,response_status,response_json FROM todo_series_requests WHERE device_id=?1 AND request_id=?2",(&device.device_id,&request.request_id),|r|Ok((r.get::<_,String>(0)?,r.get::<_,u16>(1)?,r.get::<_,String>(2)?))).optional()?;
    if let Some((original, status, body)) = prior {
        if original != canonical {
            return Err(ApiError::conflict("idempotency_key_reused"));
        }
        return Reply::from_cached(status, &body);
    }
    let current = tx
        .query_row(
            "SELECT id,version,deleted,data FROM todo_series WHERE id=?1",
            [&request.todo_series_id],
            TodoSeries::from_row,
        )
        .optional()?;
    let reference: i64 = tx.query_row(
        "SELECT coalesce(max(sequence),0) FROM sync_changes",
        [],
        |r| r.get(0),
    )?;
    let reply = if let Operation::Materialize { date, .. } = &request.operation {
        let id = occurrence_id(&request.todo_series_id, date);
        let existing=tx.query_row("SELECT id,version,deleted,title,completed,deadline,plan,relations,extra_plans,completed_at,source,skipped FROM todos WHERE id=?1",[&id],Todo::from_row).optional()?;
        let mut outcome = request.materialize(current.as_ref(), existing.as_ref());
        if let Ok((todo, false)) = &outcome
            && let Some(code) = relations::live_todo_error(tx, todo)?
        {
            outcome = Err(code);
        }
        match outcome {
            Ok((todo, true)) => Reply::ok(json!({"todo":todo,"sequence":null,"existing":true})),
            Ok((todo, false)) => {
                let sequence = super::super::todos::store(tx, &device.device_id, &todo)?;
                Reply::ok(json!({"todo":todo,"sequence":sequence}))
            }
            Err("occurrence_already_materialized") => Reply::conflict(
                json!({"error":"occurrence_already_materialized","current":current,"todo":existing}),
            ),
            Err(code) => Reply::conflict(json!({"error":code,"current":current})),
        }
    } else {
        let has_instances: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM todos WHERE source IS NOT NULL AND json_extract(source,'$.series_id')=?1)",
            [&request.todo_series_id],
            |r| r.get(0),
        )?;
        let mut outcome = request.apply(current.as_ref(), has_instances);
        if let Ok(series) = &outcome
            && let Some(code) = relations::live_series_error(tx, series)?
        {
            outcome = Err(code);
        }
        match outcome {
            Ok(series) => {
                // Keep canonicalization and historical receipt verification on the stored range.
                if let Some(data) = &series.data {
                    let prior = current.as_ref().and_then(|series| series.data.as_ref());
                    data.rule
                        .validate_write_interval(prior.map(|data| &data.rule))
                        .map_err(ApiError::bad_request)?;
                }
                let encoded = series
                    .data
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()
                    .map_err(|_| ApiError::internal())?;
                tx.execute("INSERT INTO todo_series(id,version,deleted,data) VALUES(?1,?2,?3,?4) ON CONFLICT(id) DO UPDATE SET version=excluded.version,deleted=excluded.deleted,data=excluded.data",(&series.id,series.version,series.deleted,&encoded))?;
                tx.execute("INSERT INTO sync_changes(entity_type,todo_series_id,version,deleted,todo_series_data,device_id) VALUES('todo_series',?1,?2,?3,?4,?5)",(&series.id,series.version,series.deleted,&encoded,&device.device_id))?;
                Reply::ok(json!({"todo_series":series,"sequence":tx.last_insert_rowid()}))
            }
            Err("version_exhausted") => return Err(ApiError::conflict("version_exhausted")),
            Err(code) => Reply::conflict(json!({"error":code,"current":current})),
        }
    };
    crate::core::sync::conflicts::capture(
        tx,
        &device.device_id,
        &super::SYNC_ENTITY,
        &canonical,
        &reply,
    )?;
    tx.execute("INSERT INTO todo_series_requests(device_id,request_id,request_json,response_status,response_json,reference_sequence) VALUES(?1,?2,?3,?4,?5,?6)",(&device.device_id,&request.request_id,canonical,reply.status.as_u16(),reply.body.to_string(),reference))?;
    Ok(reply)
}

impl TodoSeries {
    pub(crate) fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            version: row.get(1)?,
            deleted: row.get(2)?,
            data: row
                .get::<_, Option<String>>(3)?
                .map(|s| serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery))
                .transpose()?,
        })
    }
}
fn read(c: &Connection, id: &str) -> Result<Reply, ApiError> {
    if !valid_id(id) {
        return Err(ApiError::bad_request("invalid_todo_series_id"));
    }
    let series = c
        .query_row(
            "SELECT id,version,deleted,data FROM todo_series WHERE id=?1 AND deleted=0",
            [id],
            TodoSeries::from_row,
        )
        .optional()?
        .ok_or_else(|| ApiError::not_found("todo_series_not_found"))?;
    let locked: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM todos WHERE json_extract(source,'$.series_id')=?1)",
        [id],
        |r| r.get(0),
    )?;
    Ok(Reply::ok(
        json!({"rule_locked":locked||series.data.as_ref().is_some_and(|d|d.ended_on.is_some()),"todo_series":series}),
    ))
}
fn list(c: &Connection, q: List) -> Result<Reply, ApiError> {
    let limit = q.limit.unwrap_or(25);
    if !(1..=100).contains(&limit) || q.after.as_deref().is_some_and(|id| !valid_id(id)) {
        return Err(ApiError::bad_request("invalid_todo_series_query"));
    }
    let search = Search::new(q.q.as_deref()).map_err(ApiError::bad_request)?;
    let mut rows = c
        .prepare(LIST_SQL)?
        .query_map(
            (
                q.after.as_deref().unwrap_or(""),
                search.text(),
                i64::from(limit) + 1,
            ),
            TodoSeries::from_row,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let more = rows.len() > usize::from(limit);
    rows.truncate(usize::from(limit));
    let next = if more {
        rows.last().map(|s| s.id.clone())
    } else {
        None
    };
    Ok(Reply::ok(
        json!({"todo_series":rows,"has_more":more,"next_after":next}),
    ))
}
pub(crate) fn occurrences(c: &Connection, range: &Range) -> Result<Vec<Value>, ApiError> {
    let (start, end) = range.bounds()?;
    let search = Search::new(range.q.as_deref()).map_err(ApiError::bad_request)?;
    let series=c.prepare("SELECT id,version,deleted,data FROM todo_series WHERE deleted=0 ORDER BY id COLLATE BINARY LIMIT 1001")?.query_map([],TodoSeries::from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    if series.len() > 1000 {
        return Err(ApiError::bad_request("todo_series_query_limit"));
    }
    let existing=c.prepare("SELECT id FROM todos WHERE source IS NOT NULL AND json_extract(source,'$.nominal_date')>=?1 AND json_extract(source,'$.nominal_date')<?2")?.query_map((&range.start_date,&range.end_date),|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<BTreeSet<_>>>()?;
    let (mut result, mut examined) = (vec![], 0);
    for s in series {
        let d = s.data.as_ref().ok_or_else(ApiError::internal)?;
        if !d.title.to_ascii_lowercase().contains(search.text()) {
            continue;
        }
        if range
            .project_id
            .as_deref()
            .is_some_and(|id| !d.relations.as_ref().is_some_and(|r| r.references(id)))
            || range.parent_id.as_deref().is_some_and(|id| {
                d.relations.as_ref().and_then(|r| r.parent_id.as_deref()) != Some(id)
            })
        {
            continue;
        }
        let anchor = dates::date(&d.start_date).map_err(|_| ApiError::internal())?;
        let mut pos = dates::seek(anchor, &d.rule, start);
        while let Some(day) = dates::nominal(anchor, &d.rule, pos) {
            if day >= end {
                break;
            }
            pos += 1;
            examined += 1;
            if examined > 50000 {
                return Err(ApiError::bad_request("todo_series_query_limit"));
            }
            let date = day.to_string();
            if d.ended_on
                .as_deref()
                .is_some_and(|until| date.as_str() > until)
            {
                break;
            }
            let id = occurrence_id(&s.id, &date);
            if existing.contains(&id) {
                continue;
            }
            result.push(json!({"todo_id":id,"series_id":s.id,"series_version":s.version,"nominal_date":date,"title":d.title,"deadline":{"type":"date","date":date},"relations":d.relations,"virtual":true}));
            if result.len() > 10000 {
                return Err(ApiError::bad_request("todo_series_query_limit"));
            }
        }
    }
    result.sort_by_cached_key(|v| {
        (
            v["nominal_date"].as_str().unwrap_or("").to_owned(),
            v["todo_id"].as_str().unwrap_or("").to_owned(),
        )
    });
    Ok(result)
}
fn range(c: &Connection, r: Range) -> Result<Reply, ApiError> {
    Ok(Reply::ok(
        json!({"occurrences":occurrences(c,&r)?,"start_date":r.start_date,"end_date":r.end_date}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recurring_todo_filters_exclude_unrelated_templates_before_expansion() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE todo_series(id TEXT,version INTEGER,deleted INTEGER,data TEXT); CREATE TABLE todos(id TEXT,source TEXT)").unwrap();
        for index in 0..151 {
            let group = if index == 150 { "target" } else { "unrelated" };
            let data = json!({"start_date":"2026-01-01","rule":{"frequency":"daily","interval":1,"weekdays":[],"ending":{"type":"never"}},"title":group,"relations":{"parent_id":format!("{group}-parent"),"primary_project_id":format!("{group}-project"),"project_ids":[]},"ended_on":null});
            c.execute(
                "INSERT INTO todo_series VALUES(?1,1,0,?2)",
                (format!("series-{index:03}"), data.to_string()),
            )
            .unwrap();
        }
        let materialized = occurrence_id("series-150", "2026-06-15");
        c.execute(
            "INSERT INTO todos VALUES(?1,?2)",
            (
                &materialized,
                json!({"series_id":"series-150","nominal_date":"2026-06-15"}).to_string(),
            ),
        )
        .unwrap();
        for (q, project_id, parent_id) in [
            (Some("TARGET"), None, None),
            (None, Some("target-project"), None),
            (None, None, Some("target-parent")),
        ] {
            let range = Range {
                start_date: "2026-01-01".into(),
                end_date: "2027-01-01".into(),
                q: q.map(str::to_owned),
                project_id: project_id.map(str::to_owned),
                parent_id: parent_id.map(str::to_owned),
            };
            let result = occurrences(&c, &range);
            assert!(
                result.is_ok(),
                "Unrelated templates must not exhaust a filtered recurrence window"
            );
            let result = result.ok().unwrap();
            assert_eq!(result.len(), 364);
            assert!(
                result
                    .iter()
                    .all(|v| v["series_id"] == "series-150" && v["todo_id"] != materialized)
            );
            assert_eq!(result.first().unwrap()["nominal_date"], "2026-01-01");
            assert_eq!(result.last().unwrap()["nominal_date"], "2026-12-31");
        }
    }
}
