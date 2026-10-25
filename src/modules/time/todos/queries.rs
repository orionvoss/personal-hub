use super::model::{List, Status, Todo};
use crate::core::{
    http::{ApiError, Reply},
    identity::valid_id,
};
use rusqlite::{OptionalExtension, Row, Transaction};
use serde_json::json;

impl Todo {
    pub(crate) fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            version: row.get(1)?,
            deleted: row.get(2)?,
            title: row.get(3)?,
            completed: row.get(4)?,
        })
    }
}

pub(super) fn read(transaction: &Transaction<'_>, id: &str) -> Result<Reply, ApiError> {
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

pub(super) fn list(transaction: &Transaction<'_>, query: List) -> Result<Reply, ApiError> {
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
