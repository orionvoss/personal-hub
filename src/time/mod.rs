//! Time owns separate todo and calendar rules and their authoritative current tables.
//! sync_changes contains immutable historical snapshots, never a second writable model.
pub mod dates;
pub mod events;
pub mod http;
pub mod page;

use rusqlite::{OptionalExtension, Row, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    auth::{Device, valid_id},
    http::{ApiError, Reply},
};

pub const TITLE_MAX_BYTES: usize = 1024;

pub fn valid_title(title: &str) -> bool {
    !title.trim().is_empty() && title.len() <= TITLE_MAX_BYTES && !title.contains('\0')
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Todo {
    pub id: String,
    pub version: i64,
    pub deleted: bool,
    pub title: Option<String>,
    pub completed: Option<bool>,
}

impl Todo {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            version: row.get(1)?,
            deleted: row.get(2)?,
            title: row.get(3)?,
            completed: row.get(4)?,
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mutation {
    pub request_id: String,
    pub todo_id: String,
    pub base_version: i64,
    pub operation: Operation,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    Create { title: String },
    SetTitle { title: String },
    SetCompleted { completed: bool },
    Delete {},
}

impl Mutation {
    pub fn valid(&self) -> bool {
        valid_id(&self.request_id)
            && valid_id(&self.todo_id)
            && self.base_version >= 0
            && match &self.operation {
                Operation::Create { title } => self.base_version == 0 && valid_title(title),
                Operation::SetTitle { title } => valid_title(title),
                _ => true,
            }
    }

    // A new key with a matching base version always creates one new version,
    // even if the explicit target state already holds. Same-key retries never do.
    pub fn apply(&self, current: Option<&Todo>) -> Result<Todo, &'static str> {
        if current.is_some_and(|todo| todo.deleted) {
            return Err("todo_deleted");
        }
        if current.map_or(0, |todo| todo.version) != self.base_version
            || (current.is_none() && !matches!(self.operation, Operation::Create { .. }))
            || (current.is_some() && matches!(self.operation, Operation::Create { .. }))
        {
            return Err("version_conflict");
        }
        let version = self
            .base_version
            .checked_add(1)
            .ok_or("version_exhausted")?;
        let (deleted, title, completed) = match &self.operation {
            Operation::Create { title } => (false, Some(title.clone()), Some(false)),
            Operation::SetTitle { title } => (
                false,
                Some(title.clone()),
                current.and_then(|todo| todo.completed),
            ),
            Operation::SetCompleted { completed } => (
                false,
                current.and_then(|todo| todo.title.clone()),
                Some(*completed),
            ),
            Operation::Delete {} => (true, None, None),
        };
        Ok(Todo {
            id: self.todo_id.clone(),
            version,
            deleted,
            title,
            completed,
        })
    }
}

pub fn mutate(
    transaction: &Transaction<'_>,
    device: Device,
    request: Mutation,
) -> Result<Reply, ApiError> {
    if device.baseline_required {
        return Err(ApiError::conflict("baseline_required"));
    }
    if !request.valid() {
        return Err(ApiError::bad_request("invalid_todo_mutation"));
    }
    // Includes the path ID and operation (therefore the method/path meaning).
    // Typed serialization preserves text exactly, normalizes JSON property order,
    // and cannot replay a title response as a completion or delete response.
    let canonical = serde_json::to_string(&request).map_err(|_| ApiError::internal())?;
    let cached = transaction.query_row(
        "SELECT request_json, response_status, response_json FROM todo_requests WHERE device_id=?1 AND request_id=?2",
        (&device.device_id, &request.request_id),
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, u16>(1)?, row.get::<_, String>(2)?)),
    ).optional()?;
    if let Some((prior, status, body)) = cached {
        if prior != canonical {
            return Err(ApiError::conflict("idempotency_key_reused"));
        }
        return Reply::from_cached(status, &body);
    }
    let current = transaction
        .query_row(
            "SELECT id, version, deleted, title, completed FROM todos WHERE id=?1",
            [&request.todo_id],
            Todo::from_row,
        )
        .optional()?;
    let reply = match request.apply(current.as_ref()) {
        Ok(todo) => {
            transaction.execute(
                "INSERT INTO todos(id,version,deleted,title,completed) VALUES(?1,?2,?3,?4,?5)
                 ON CONFLICT(id) DO UPDATE SET version=excluded.version, deleted=excluded.deleted, title=excluded.title, completed=excluded.completed",
                (&todo.id, todo.version, todo.deleted, &todo.title, todo.completed),
            )?;
            transaction.execute(
                "INSERT INTO sync_changes(entity_type,todo_id,version,deleted,title,completed,device_id) VALUES('todo',?1,?2,?3,?4,?5,?6)",
                (&todo.id, todo.version, todo.deleted, &todo.title, todo.completed, &device.device_id),
            )?;
            Reply::ok(json!({"todo": todo, "sequence": transaction.last_insert_rowid()}))
        }
        Err("version_exhausted") => return Err(ApiError::conflict("version_exhausted")),
        Err(code) => Reply::conflict(json!({"error": code, "current": current})),
    };
    transaction.execute(
        "INSERT INTO todo_requests(device_id,request_id,request_json,response_status,response_json) VALUES(?1,?2,?3,?4,?5)",
        (&device.device_id, &request.request_id, canonical, reply.status.as_u16(), reply.body.to_string()),
    )?;
    Ok(reply)
}

pub fn read(transaction: &Transaction<'_>, id: &str) -> Result<Reply, ApiError> {
    if !valid_id(id) {
        return Err(ApiError::bad_request("invalid_todo_id"));
    }
    let todo = transaction
        .query_row(
            "SELECT id,version,deleted,title,completed FROM todos WHERE id=?1 AND deleted=0",
            [id],
            Todo::from_row,
        )
        .optional()?
        .ok_or_else(|| ApiError::not_found("todo_not_found"))?;
    Ok(Reply::ok(json!({"todo": todo})))
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    #[default]
    All,
    Incomplete,
    Completed,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct List {
    #[serde(default)]
    pub status: Status,
}

pub fn list(transaction: &Transaction<'_>, query: List) -> Result<Reply, ApiError> {
    let completed: Option<bool> = match query.status {
        Status::All => None,
        Status::Incomplete => Some(false),
        Status::Completed => Some(true),
    };
    // One snapshot, no pagination. IDs use ASCII and SQLite BINARY ordering.
    let todos = transaction
        .prepare(
            "SELECT id,version,deleted,title,completed FROM todos
         WHERE deleted=0 AND (?1 IS NULL OR completed=?1) ORDER BY id COLLATE BINARY ASC",
        )?
        .query_map([completed], Todo::from_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Reply::ok(json!({"todos": todos})))
}

#[cfg(test)]
mod tests;
