use super::model::{Mutation, Todo};
use crate::core::{
    http::{ApiError, Reply},
    identity::Device,
};
use rusqlite::{OptionalExtension, Transaction};
use serde_json::json;

pub(super) fn mutate(
    transaction: &Transaction<'_>,
    device: Device,
    mut request: Mutation,
) -> Result<Reply, ApiError> {
    if device.baseline_required {
        return Err(ApiError::conflict("baseline_required"));
    }
    request.normalize().map_err(ApiError::bad_request)?;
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
            "SELECT id, version, deleted, title, completed, deadline, plan FROM todos WHERE id=?1",
            [&request.todo_id],
            Todo::from_row,
        )
        .optional()?;
    let reply = match request.apply(current.as_ref()) {
        Ok(todo) => {
            let deadline = todo
                .deadline
                .as_ref()
                .map(serde_json::to_string)
                .transpose()
                .map_err(|_| ApiError::internal())?;
            let plan = todo
                .plan
                .as_ref()
                .map(serde_json::to_string)
                .transpose()
                .map_err(|_| ApiError::internal())?;
            transaction.execute(
                "INSERT INTO todos(id,version,deleted,title,completed,deadline,plan) VALUES(?1,?2,?3,?4,?5,?6,?7)
                 ON CONFLICT(id) DO UPDATE SET version=excluded.version, deleted=excluded.deleted, title=excluded.title, completed=excluded.completed, deadline=excluded.deadline, plan=excluded.plan",
                (&todo.id, todo.version, todo.deleted, &todo.title, todo.completed, &deadline, &plan),
            )?;
            transaction.execute(
                "INSERT INTO sync_changes(entity_type,todo_id,version,deleted,title,completed,device_id,deadline,plan) VALUES('todo',?1,?2,?3,?4,?5,?6,?7,?8)",
                (&todo.id, todo.version, todo.deleted, &todo.title, todo.completed, &device.device_id, &deadline, &plan),
            )?;
            Reply::ok(json!({"todo": todo, "sequence": transaction.last_insert_rowid()}))
        }
        Err("version_exhausted") => return Err(ApiError::conflict("version_exhausted")),
        Err(code) => Reply::conflict(json!({"error": code, "current": current})),
    };
    crate::core::sync::conflicts::capture(
        transaction,
        &device.device_id,
        "todo",
        &canonical,
        &reply,
    )?;
    transaction.execute(
        "INSERT INTO todo_requests(device_id,request_id,request_json,response_status,response_json) VALUES(?1,?2,?3,?4,?5)",
        (&device.device_id, &request.request_id, canonical, reply.status.as_u16(), reply.body.to_string()),
    )?;
    Ok(reply)
}
