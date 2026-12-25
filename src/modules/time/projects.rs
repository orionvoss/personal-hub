//! Project/period authority, rules, commands, queries, and HTTP routes;
//! no scheduling or task ownership by containment.
use crate::{
    core::{
        http::{ApiError, Reply},
        identity::{self as auth, Credential, OwnerContext, valid_id},
        storage::Database,
        sync,
    },
    modules::time::{dates, relations::live_project_error, valid_title},
};
use axum::{
    Json, Router,
    extract::{
        Path, State,
        rejection::{JsonRejection, PathRejection},
    },
    http::HeaderMap,
    routing::get,
};
use rusqlite::{Connection, OptionalExtension, Row, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Arc;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProjectData {
    pub(crate) kind: Kind,
    pub(crate) title: String,
    pub(crate) description: Option<String>,
    pub(crate) start_date: Option<String>,
    pub(crate) end_date: Option<String>,
    pub(crate) parent_id: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
    Project,
    Period,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Project {
    pub(crate) id: String,
    pub(crate) version: i64,
    pub(crate) deleted: bool,
    pub(crate) data: Option<ProjectData>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Mutation {
    pub(crate) request_id: String,
    pub(crate) project_id: String,
    pub(crate) base_version: i64,
    pub(crate) operation: Operation,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Operation {
    Create { data: ProjectData },
    Replace { data: ProjectData },
    Delete {},
}

fn decode_sync_row(row: &Row<'_>) -> rusqlite::Result<serde_json::Value> {
    let encoded: Option<String> = row.get("project_data")?;
    let data = encoded
        .map(|s| serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery))
        .transpose()?;
    Ok(json!(Project {
        id: row.get("project_id")?,
        version: row.get("version")?,
        deleted: row.get("deleted")?,
        data,
    }))
}

pub(crate) const SYNC_ENTITY: crate::core::sync::EntityAdapter = crate::core::sync::EntityAdapter {
    entity_type: "project",
    scope: crate::core::sync::Module::Time,
    request_table: "project_requests",
    sync_columns: &["project_id", "project_data"],
    decode_sync_row,
    receipt_sequence_sql: None,
};

fn search_project(
    _: &Connection,
    id: String,
    _: String,
    encoded: String,
) -> Result<crate::core::search::Item, ApiError> {
    let data: serde_json::Value =
        serde_json::from_str(&encoded).map_err(|_| ApiError::internal())?;
    let title = crate::core::search::text(&data, "title").into();
    let detail = crate::core::search::join(&[
        crate::core::search::text(&data, "start_date"),
        crate::core::search::text(&data, "end_date"),
        &crate::core::search::excerpt(crate::core::search::text(&data, "description")),
    ]);
    let href = format!("/calendar?open=project&id={id}");
    Ok(crate::core::search::Item {
        kind: "project",
        id,
        title,
        detail,
        href,
    })
}

pub(crate) const SEARCH_SOURCE: crate::core::search::SearchSource =
    crate::core::search::SearchSource {
        kind: "project",
        exact_sql: "SELECT id,'project',data FROM time_projects WHERE deleted=0 AND id=?1 AND (?2='' OR instr(lower(json_extract(data,'$.title')||' '||coalesce(json_extract(data,'$.description'),'')),?2)>0) ORDER BY id COLLATE BINARY LIMIT ?3",
        list_sql: "SELECT id,'project',data FROM time_projects WHERE deleted=0 AND ?1 IS NULL AND (?2='' OR instr(lower(json_extract(data,'$.title')||' '||coalesce(json_extract(data,'$.description'),'')),?2)>0) ORDER BY id COLLATE BINARY LIMIT ?3",
        project: search_project,
    };

impl ProjectData {
    pub(crate) fn normalize(&mut self) -> Result<(), &'static str> {
        if !valid_title(&self.title)
            || self
                .description
                .as_ref()
                .is_some_and(|s| s.len() > 8192 || s.contains('\0'))
        {
            return Err("invalid_project_text");
        }
        for date in [&self.start_date, &self.end_date].into_iter().flatten() {
            dates::date(date)?;
        }
        if self
            .start_date
            .as_ref()
            .zip(self.end_date.as_ref())
            .is_some_and(|(a, b)| a > b)
        {
            return Err("invalid_project_dates");
        }
        if self.parent_id.as_deref().is_some_and(|id| !valid_id(id)) {
            return Err("invalid_project_parent");
        }
        Ok(())
    }
    pub(crate) fn valid(&self) -> bool {
        let mut v = self.clone();
        v.normalize().is_ok() && v == *self
    }
}
impl Project {
    pub(crate) fn valid(&self) -> bool {
        valid_id(&self.id)
            && self.version > 0
            && if self.deleted {
                self.data.is_none()
            } else {
                self.data.as_ref().is_some_and(ProjectData::valid)
            }
    }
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
impl Mutation {
    pub(crate) fn normalize(&mut self) -> Result<(), &'static str> {
        if !valid_id(&self.request_id) || !valid_id(&self.project_id) || self.base_version < 0 {
            return Err("invalid_project_mutation");
        }
        match &mut self.operation {
            Operation::Create { data } => {
                if self.base_version != 0 {
                    return Err("invalid_project_mutation");
                }
                data.normalize()?;
            }
            Operation::Replace { data } => data.normalize()?,
            Operation::Delete {} => {}
        }
        Ok(())
    }
    pub(crate) fn apply(&self, current: Option<&Project>) -> Result<Project, &'static str> {
        if current.is_some_and(|e| e.deleted) {
            return Err("project_deleted");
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
        Ok(Project {
            id: self.project_id.clone(),
            version,
            deleted: data.is_none(),
            data,
        })
    }
    pub(crate) fn valid(&self) -> bool {
        let mut copy = self.clone();
        copy.normalize().is_ok()
            && serde_json::to_string(&copy).ok() == serde_json::to_string(self).ok()
    }
}

fn mutate(
    tx: &Transaction<'_>,
    device: OwnerContext,
    mut request: Mutation,
) -> Result<Reply, ApiError> {
    request.normalize().map_err(ApiError::bad_request)?;
    let canonical = serde_json::to_string(&request).map_err(|_| ApiError::internal())?;
    crate::core::sync::check_receipt(
        tx,
        "project",
        &device.receipt_namespace,
        &request.request_id,
    )?;
    let cached=tx.query_row("SELECT request_json,response_status,response_json FROM project_requests WHERE receipt_namespace=?1 AND request_id=?2",
        (&device.receipt_namespace,&request.request_id),|r|Ok((r.get::<_,String>(0)?,r.get::<_,u16>(1)?,r.get::<_,String>(2)?))).optional()?;
    if let Some((prior, status, body)) = cached {
        if !crate::core::storage::same_json(&prior, &canonical) {
            return Err(ApiError::conflict("idempotency_key_reused"));
        }
        return Reply::from_cached(status, &body);
    }
    let current = tx
        .query_row(
            "SELECT id,version,deleted,data FROM time_projects WHERE id=?1",
            [&request.project_id],
            Project::from_row,
        )
        .optional()?;
    let reference: i64 = tx.query_row(
        "SELECT coalesce(max(sequence),0) FROM object_changes",
        [],
        |r| r.get(0),
    )?;
    let mut effect = request.apply(current.as_ref()).map_err(str::to_owned);
    if let Ok(project) = &effect
        && let Some(code) = live_project_error(tx, project)?
    {
        effect = Err(code);
    }
    let reply = match effect {
        Ok(project) => {
            let data = project
                .data
                .as_ref()
                .map(serde_json::to_string)
                .transpose()
                .map_err(|_| ApiError::internal())?;
            tx.execute("INSERT INTO time_projects(id,version,deleted,data) VALUES(?1,?2,?3,?4) ON CONFLICT(id) DO UPDATE SET version=excluded.version,deleted=excluded.deleted,data=excluded.data",
                (&project.id,project.version,project.deleted,&data))?;
            tx.execute("INSERT INTO object_changes(entity_type,project_id,version,deleted,project_data,receipt_namespace) VALUES('project',?1,?2,?3,?4,?5)",
                (&project.id,project.version,project.deleted,&data,&device.receipt_namespace))?;
            Reply::ok(json!({"project":project,"sequence":tx.last_insert_rowid()}))
        }
        Err(code) if code == "version_exhausted" => {
            return Err(ApiError::conflict("version_exhausted"));
        }
        Err(code) => Reply::conflict(json!({"error":code,"current":current})),
    };
    tx.execute("INSERT INTO project_requests(receipt_namespace,request_id,request_json,response_status,response_json,reference_sequence) VALUES(?1,?2,?3,?4,?5,?6)",
        (&device.receipt_namespace,&request.request_id,canonical,reply.status.as_u16(),reply.body.to_string(),reference))?;
    Ok(reply)
}

fn read(c: &Connection, id: &str) -> Result<Reply, ApiError> {
    if !valid_id(id) {
        return Err(ApiError::bad_request("invalid_project_id"));
    }
    let p = c
        .query_row(
            "SELECT id,version,deleted,data FROM time_projects WHERE id=?1 AND deleted=0",
            [id],
            Project::from_row,
        )
        .optional()?
        .ok_or_else(|| ApiError::not_found("project_not_found"))?;
    Ok(Reply::ok(json!({"project":p})))
}
fn list(c: &Connection) -> Result<Reply, ApiError> {
    let rows=c.prepare("SELECT id,version,deleted,data FROM time_projects WHERE deleted=0 ORDER BY id COLLATE BINARY LIMIT 10001")?.query_map([],Project::from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    if rows.len() > 10000 {
        return Err(ApiError::bad_request("project_query_limit"));
    }
    Ok(Reply::ok(json!({"projects":rows})))
}

pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/projects", get(list_handler).post(create_handler))
        .route(
            "/projects/{id}",
            get(read_handler)
                .put(replace_handler)
                .delete(delete_handler),
        )
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    request_id: String,
    id: String,
    base_version: i64,
    data: ProjectData,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Replace {
    request_id: String,
    base_version: i64,
    data: ProjectData,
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
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                project_id: r.id,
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
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_project_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                project_id: id,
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
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_project_id"))?;
        let Json(r) = body.map_err(|_| ApiError::bad_request("invalid_json"))?;
        mutate(
            tx,
            device,
            Mutation {
                request_id: r.request_id,
                project_id: id,
                base_version: r.base_version,
                operation: Operation::Delete {},
            },
        )
    })
    .await
}
async fn list_handler(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    auth::authorized_read(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        list(tx)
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
        let Path(id) = id.map_err(|_| ApiError::bad_request("invalid_project_id"))?;
        read(tx, &id)
    })
    .await
}
