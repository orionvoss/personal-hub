//! Todo history/receipt checks with explicit schema-5 through schema-9 adapters.
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};

use super::{super::error::Context, database::no_violations};
use crate::{
    core::identity::valid_id,
    modules::time::{
        text::valid_title,
        todos::{Mutation, Todo},
    },
};

fn at(connection: &Connection, id: &str, version: i64, schema: i32) -> Result<Todo, String> {
    connection
        .query_row(
            &format!(
                "SELECT todo_id,version,deleted,title,completed,{},{},{},{},{},{},{} FROM sync_changes
         WHERE entity_type='todo' AND todo_id=?1 AND version=?2",
                if schema >= 8 { "deadline" } else { "NULL" },
                if schema >= 9 { "plan" } else { "NULL" },
                if schema >= 15 { "relations" } else { "NULL" },
                if schema >= 16 {
                    "todo_extra_plans"
                } else {
                    "NULL"
                },
                if schema >= 16 {
                    "todo_completed_at"
                } else {
                    "NULL"
                },
                if schema >= 17 { "todo_source" } else { "NULL" },
                if schema >= 17 { "todo_skipped" } else { "NULL" }
            ),
            (id, version),
            Todo::from_row,
        )
        .context("todo receipt is missing retained history")
}

pub(super) fn validate(connection: &Connection, schema: i32) -> Result<(), String> {
    for sql in [
        "SELECT count(*) FROM todos t LEFT JOIN sync_changes c ON c.todo_id=t.id AND c.version=t.version
         WHERE c.sequence IS NULL OR c.deleted IS NOT t.deleted OR c.title IS NOT t.title OR c.completed IS NOT t.completed
         OR t.version!=(SELECT max(version) FROM sync_changes WHERE todo_id=t.id)",
        "SELECT count(*) FROM (SELECT todo_id FROM sync_changes WHERE entity_type='todo' GROUP BY todo_id
         HAVING min(version)!=1 OR max(version)!=count(*))",
        "SELECT count(*) FROM sync_changes c JOIN todos t ON t.id=c.todo_id
         WHERE c.deleted=1 AND (c.version=1 OR c.version!=t.version)",
        "SELECT count(*) FROM sync_changes c WHERE c.entity_type='todo' AND c.version>1 AND c.sequence<=
         (SELECT p.sequence FROM sync_changes p WHERE p.todo_id=c.todo_id AND p.version=c.version-1)",
    ] {
        no_violations(connection, sql)?;
    }
    no_violations(
        connection,
        if schema >= 16 {
            "SELECT count(*) FROM sync_changes WHERE entity_type='todo' AND version=1 AND deleted!=0"
        } else {
            "SELECT count(*) FROM sync_changes WHERE entity_type='todo' AND version=1 AND (deleted!=0 OR completed!=0)"
        },
    )?;
    if schema >= 8 {
        no_violations(
            connection,
            "SELECT count(*) FROM todos t JOIN sync_changes c ON c.todo_id=t.id AND c.version=t.version WHERE c.deadline IS NOT t.deadline",
        )?;
    }
    if schema >= 9 {
        no_violations(
            connection,
            "SELECT count(*) FROM todos t JOIN sync_changes c ON c.todo_id=t.id AND c.version=t.version WHERE c.plan IS NOT t.plan",
        )?;
    }
    if schema >= 15 {
        no_violations(
            connection,
            "SELECT count(*) FROM todos t JOIN sync_changes c ON c.todo_id=t.id AND c.version=t.version WHERE c.relations IS NOT t.relations",
        )?;
    }
    if schema >= 16 {
        no_violations(
            connection,
            "SELECT count(*) FROM todos t JOIN sync_changes c ON c.todo_id=t.id AND c.version=t.version WHERE c.todo_extra_plans IS NOT t.extra_plans OR c.todo_completed_at IS NOT t.completed_at",
        )?;
    }
    if schema >= 17 {
        no_violations(
            connection,
            "SELECT count(*) FROM todos t JOIN sync_changes c ON c.todo_id=t.id AND c.version=t.version WHERE c.todo_source IS NOT t.source OR c.todo_skipped IS NOT t.skipped",
        )?;
        no_violations(
            connection,
            "SELECT count(*) FROM sync_changes c JOIN sync_changes p ON p.todo_id=c.todo_id AND p.version=c.version-1 WHERE c.entity_type='todo' AND c.todo_source IS NOT p.todo_source",
        )?;
    }
    // Rust Unicode whitespace validation is deliberately the same as the HTTP rule.
    // SQLite trim() alone does not recognize all Unicode whitespace characters.
    let mut statement = connection.prepare(
        &format!("SELECT todo_id,version,deleted,title,completed,{},{},{},{},{},{},{} FROM sync_changes WHERE entity_type='todo'", if schema >= 8 { "deadline" } else { "NULL" }, if schema >= 9 { "plan" } else { "NULL" }, if schema>=15 {"relations"}else{"NULL"}, if schema>=16 {"todo_extra_plans"}else{"NULL"}, if schema>=16 {"todo_completed_at"}else{"NULL"}, if schema>=17 {"todo_source"}else{"NULL"}, if schema>=17 {"todo_skipped"}else{"NULL"})
    ).context("cannot inspect todo history")?;
    let todos = statement
        .query_map([], |row| {
            Ok((
                Todo::from_row(row)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, Option<String>>(8)?,
                row.get::<_, Option<String>>(10)?,
                row.get::<_, Option<bool>>(11)?,
            ))
        })
        .context("cannot read todo history")?;
    for todo in todos {
        let (
            todo,
            encoded,
            encoded_plan,
            encoded_relations,
            encoded_extra_plans,
            encoded_source,
            encoded_skipped,
        ) = todo.context("invalid todo snapshot")?;
        if todo.deadline.as_ref().is_some_and(|d| !d.valid())
            || todo
                .deadline
                .as_ref()
                .map(serde_json::to_string)
                .transpose()
                .context("invalid deadline encoding")?
                != encoded
        {
            return Err("invalid canonical todo deadline".to_owned());
        }
        if todo.plan.as_ref().is_some_and(|p| !p.valid())
            || todo
                .plan
                .as_ref()
                .map(serde_json::to_string)
                .transpose()
                .context("invalid plan encoding")?
                != encoded_plan
        {
            return Err("invalid canonical todo plan".to_owned());
        }
        if todo.relations.as_ref().is_some_and(|r| !r.valid())
            || todo
                .relations
                .as_ref()
                .map(serde_json::to_string)
                .transpose()
                .context("invalid relations encoding")?
                != encoded_relations
        {
            return Err("invalid canonical todo relations".into());
        }
        let canonical_extra_plans = if todo.extra_plans.is_empty() {
            None
        } else {
            Some(serde_json::to_string(&todo.extra_plans).context("invalid extra plans encoding")?)
        };
        if !todo.valid_execution() || canonical_extra_plans != encoded_extra_plans {
            return Err("invalid canonical todo execution".into());
        }
        if !todo.valid_recurrence()
            || todo
                .source
                .as_ref()
                .map(serde_json::to_string)
                .transpose()
                .context("invalid todo source encoding")?
                != encoded_source
            || encoded_skipped != todo.skipped.then_some(true)
        {
            return Err("invalid canonical todo recurrence".into());
        }
        if !valid_id(&todo.id)
            || todo.version < 1
            || if todo.deleted {
                todo.title.is_some()
                    || todo.completed.is_some()
                    || todo.deadline.is_some()
                    || todo.plan.is_some()
                    || todo.relations.is_some()
                    || !todo.extra_plans.is_empty()
                    || todo.completed_at.is_some()
                    || todo.skipped
            } else {
                !todo.title.as_deref().is_some_and(valid_title) || todo.completed.is_none()
            }
        {
            return Err("invalid todo history fields".to_owned());
        }
    }
    validate_cache(connection, schema)
}

fn validate_cache(connection: &Connection, schema: i32) -> Result<(), String> {
    let mut statement = connection.prepare(
        &format!("SELECT device_id,request_id,request_json,response_status,response_json,{} FROM todo_requests",if schema>=15 {"reference_sequence"}else{"NULL"})
    ).context("cannot inspect todo receipts")?;
    let mut rows = statement.query([]).context("cannot read todo receipts")?;
    while let Some(row) = rows.next().context("cannot read todo receipt")? {
        let device: String = row.get(0).context("invalid todo receipt device")?;
        let key: String = row.get(1).context("invalid todo receipt key")?;
        let canonical: String = row.get(2).context("invalid todo request")?;
        let status: u16 = row.get(3).context("invalid todo receipt status")?;
        let encoded: String = row.get(4).context("invalid todo response")?;
        let request: Mutation =
            serde_json::from_str(&canonical).context("invalid todo request format")?;
        let response: Value =
            serde_json::from_str(&encoded).context("invalid todo response format")?;
        if !valid_id(&device)
            || request.request_id != key
            || !request.valid()
            || (schema < 8 && !request.legacy())
            || (schema < 9 && request.planning())
            || (schema < 15 && request.organized())
            || (schema < 16 && request.scheduled())
            || (schema < 17 && request.recurring())
            || serde_json::to_string(&request).context("cannot normalize todo request")?
                != canonical
        {
            return Err("invalid todo idempotency request fields".to_owned());
        }
        let reference: Option<i64> = row.get(5).context("invalid relation reference")?;
        if reference.is_some() {
            continue;
        } // Schema 15 writes are replayed against the full graph.
        if request.organized() || request.recurring() {
            return Err("organized request lacks reference sequence".into());
        }
        if status == 200 {
            let sequence = response["sequence"]
                .as_i64()
                .filter(|sequence| *sequence > 0)
                .ok_or("invalid todo receipt sequence")?;
            let (id, version, source): (String, i64, String) = connection.query_row(
                "SELECT todo_id,version,device_id FROM sync_changes WHERE entity_type='todo' AND sequence=?1",
                [sequence], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            ).context("todo receipt does not reference a todo event")?;
            let prior = if request.base_version == 0 {
                None
            } else {
                Some(at(
                    connection,
                    &request.todo_id,
                    request.base_version,
                    schema,
                )?)
            };
            let expected = request
                .apply(prior.as_ref())
                .map_err(|_| "invalid todo success transition")?;
            if id != request.todo_id
                || source != device
                || version != expected.version
                || at(connection, &id, version, schema)? != expected
                || response != json!({"todo": expected, "sequence": sequence})
            {
                return Err("todo request, response and change disagree".to_owned());
            }
        } else if status == 409 {
            let current = response
                .get("current")
                .ok_or("todo conflict is missing current")?;
            let todo = if current.is_null() {
                None
            } else {
                let todo: Todo = serde_json::from_value(current.clone())
                    .context("invalid todo conflict snapshot")?;
                if todo.id != request.todo_id
                    || at(connection, &todo.id, todo.version, schema)? != todo
                {
                    return Err("todo conflict differs from retained history".to_owned());
                }
                Some(todo)
            };
            let code = request
                .apply(todo.as_ref())
                .err()
                .filter(|code| *code != "version_exhausted")
                .ok_or("invalid cached todo conflict")?;
            if response != json!({"error": code, "current": todo}) {
                return Err("todo conflict and request disagree".to_owned());
            }
        } else {
            return Err("unsupported todo receipt status".to_owned());
        }
    }
    // No current row may exist without a history. The checks above also require
    // every history to have one atomic receipt (combined in validation::database).
    let orphan: Option<i64> = connection.query_row(
        "SELECT 1 FROM todos WHERE id NOT IN (SELECT todo_id FROM sync_changes WHERE entity_type='todo') LIMIT 1",
        [], |row| row.get(0),
    ).optional().context("cannot inspect orphan todos")?;
    if orphan.is_some() {
        return Err("todo has no change history".to_owned());
    }
    Ok(())
}
