//! Todo authority, rules, transactional writes and HTTP adaptation.
pub(crate) mod http;
mod queries;
mod rules;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_execution;

pub(crate) use queries::{plan_range, range};

use super::relations::Relations;
use crate::core::{
    http::{ApiError, Reply},
    identity::OwnerContext,
};
use rusqlite::{OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Todo {
    pub(crate) id: String,
    pub(crate) version: i64,
    pub(crate) deleted: bool,
    pub(crate) title: Option<String>,
    pub(crate) completed: Option<bool>,
    // Optional fields are omitted in canonical snapshots and receipts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) deadline: Option<Deadline>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) plan: Option<Plan>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) relations: Option<Relations>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) extra_plans: Vec<Plan>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) completed_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) source: Option<TodoSource>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) skipped: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct TodoSource {
    pub(crate) series_id: String,
    pub(crate) nominal_date: String,
    pub(crate) series_version: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(untagged, deny_unknown_fields)]
pub(crate) enum Plan {
    Timed {
        start_at: String,
        end_at: String,
        time_zone: String,
    },
    AllDay {
        date: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Deadline {
    Date { date: String },
    Instant { at: String, time_zone: String },
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Mutation {
    pub(crate) request_id: String,
    pub(crate) todo_id: String,
    pub(crate) base_version: i64,
    pub(crate) operation: Operation,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Operation {
    // Schema 30 receipts may still carry the former operation tags.
    #[serde(
        alias = "create_with_deadline",
        alias = "create_with_plan",
        alias = "create_organized",
        alias = "create_scheduled"
    )]
    Create(Changes),
    #[serde(
        alias = "set_title",
        alias = "set_deadline",
        alias = "set_completed",
        alias = "set_plan",
        alias = "set_relations",
        alias = "set_skipped",
        alias = "set_details",
        alias = "set_planned_details",
        alias = "set_organized_details",
        alias = "set_scheduled_details",
        alias = "set_recurring_details"
    )]
    Update(Changes),
    Delete,
}

// The outer Option records presence. Only nullable fields accept an explicit null.
fn present<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Changes {
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    title: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    deadline: Option<Option<Deadline>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    plan: Option<Option<Plan>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    extra_plans: Option<Vec<Plan>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    completed: Option<bool>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    completed_at: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    relations: Option<Option<Relations>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    skipped: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    #[default]
    All,
    Incomplete,
    Completed,
    Skipped,
}
impl Status {
    fn completed(&self) -> Option<bool> {
        match self {
            Self::All => None,
            Self::Incomplete => Some(false),
            Self::Completed => Some(true),
            Self::Skipped => Some(false),
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    #[serde(default)]
    status: Status,
    due: Option<Due>,
    plan: Option<PlanFilter>,
    time_zone: Option<String>,
    project_id: Option<String>,
    parent_id: Option<String>,
    #[serde(default)]
    include_recurring: bool,
    start_date: Option<String>,
    end_date: Option<String>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Due {
    All,
    Today,
    Overdue,
    Future,
    None,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum PlanFilter {
    All,
    Today,
    None,
}

fn decode_sync_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<serde_json::Value> {
    let parse = |column: &str| -> rusqlite::Result<Option<String>> { row.get(column) };
    Ok(json!(Todo {
        id: row.get("todo_id")?,
        version: row.get("version")?,
        deleted: row.get("deleted")?,
        title: row.get("title")?,
        completed: row.get("completed")?,
        source: parse("todo_source")?
            .map(|s| serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery))
            .transpose()?,
        skipped: row.get::<_, Option<bool>>("todo_skipped")?.unwrap_or(false),
        extra_plans: parse("todo_extra_plans")?
            .map(|s| serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery))
            .transpose()?
            .unwrap_or_default(),
        completed_at: row.get("todo_completed_at")?,
        relations: parse("relations")?
            .map(|s| serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery))
            .transpose()?,
        deadline: parse("deadline")?
            .map(|s| serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery))
            .transpose()?,
        plan: parse("plan")?
            .map(|s| serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery))
            .transpose()?,
    }))
}

pub(crate) const SYNC_ENTITY: crate::core::sync::EntityAdapter = crate::core::sync::EntityAdapter {
    entity_type: "todo",
    scope: crate::core::sync::Module::Time,
    request_table: "todo_requests",
    sync_columns: &[
        "todo_id",
        "title",
        "completed",
        "deadline",
        "plan",
        "relations",
        "todo_extra_plans",
        "todo_completed_at",
        "todo_source",
        "todo_skipped",
    ],
    decode_sync_row,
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
    let detail = if data["completed"].as_i64() == Some(1) {
        "已完成"
    } else {
        "待办"
    }
    .into();
    let href = format!("/calendar?open=todo&id={id}");
    Ok(crate::core::search::Item {
        kind: "todo",
        id,
        title,
        detail,
        href,
    })
}

pub(crate) const SEARCH_SOURCE: crate::core::search::SearchSource =
    crate::core::search::SearchSource {
        kind: "todo",
        exact_sql: "SELECT id,'todo',json_object('title',title,'completed',completed) FROM todos WHERE deleted=0 AND id=?1 AND (?2='' OR instr(lower(title),?2)>0) ORDER BY id COLLATE BINARY LIMIT ?3",
        list_sql: "SELECT id,'todo',json_object('title',title,'completed',completed) FROM todos WHERE deleted=0 AND ?1 IS NULL AND (?2='' OR instr(lower(title),?2)>0) ORDER BY id COLLATE BINARY LIMIT ?3",
        project: search_project,
    };

// Shared only with recurring-task materialization; the caller owns its receipt.
pub(crate) fn store(
    tx: &Transaction<'_>,
    receipt_namespace: &str,
    todo: &Todo,
) -> Result<i64, ApiError> {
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
    let relations = todo
        .relations
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|_| ApiError::internal())?;
    let extra_plans = if todo.extra_plans.is_empty() {
        None
    } else {
        Some(serde_json::to_string(&todo.extra_plans).map_err(|_| ApiError::internal())?)
    };
    let source = todo
        .source
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|_| ApiError::internal())?;
    let skipped = todo.skipped.then_some(1i64);
    tx.execute("INSERT INTO todos(id,version,deleted,title,completed,deadline,plan,relations,extra_plans,completed_at,source,skipped) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12) ON CONFLICT(id) DO UPDATE SET version=excluded.version,deleted=excluded.deleted,title=excluded.title,completed=excluded.completed,deadline=excluded.deadline,plan=excluded.plan,relations=excluded.relations,extra_plans=excluded.extra_plans,completed_at=excluded.completed_at,source=excluded.source,skipped=excluded.skipped",
        rusqlite::params![todo.id,todo.version,todo.deleted,todo.title,todo.completed,deadline,plan,relations,extra_plans,todo.completed_at,source,skipped])?;
    tx.execute("INSERT INTO object_changes(entity_type,todo_id,version,deleted,title,completed,receipt_namespace,deadline,plan,relations,todo_extra_plans,todo_completed_at,todo_source,todo_skipped) VALUES('todo',?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
        rusqlite::params![todo.id,todo.version,todo.deleted,todo.title,todo.completed,receipt_namespace,deadline,plan,relations,extra_plans,todo.completed_at,source,skipped])?;
    Ok(tx.last_insert_rowid())
}

fn mutate(
    transaction: &Transaction<'_>,
    device: OwnerContext,
    mut request: Mutation,
) -> Result<Reply, ApiError> {
    request.normalize().map_err(ApiError::bad_request)?;
    // Includes the path ID and operation (therefore the method/path meaning).
    // Typed serialization preserves text exactly, normalizes JSON property order,
    // and cannot replay a title response as a completion or delete response.
    let canonical = serde_json::to_string(&request).map_err(|_| ApiError::internal())?;
    crate::core::sync::check_receipt(
        transaction,
        "todo",
        &device.receipt_namespace,
        &request.request_id,
    )?;
    let cached = transaction.query_row(
        "SELECT request_json, response_status, response_json FROM todo_requests WHERE receipt_namespace=?1 AND request_id=?2",
        (&device.receipt_namespace, &request.request_id),
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, u16>(1)?, row.get::<_, String>(2)?)),
    ).optional()?;
    if let Some((prior, status, body)) = cached {
        if prior != canonical
            && serde_json::from_str::<Mutation>(&prior).map_err(|_| ApiError::internal())?
                != request
        {
            return Err(ApiError::conflict("idempotency_key_reused"));
        }
        return Reply::from_cached(status, &body);
    }
    let current = transaction
        .query_row(
            "SELECT id, version, deleted, title, completed, deadline, plan, relations, extra_plans, completed_at, source, skipped FROM todos WHERE id=?1",
            [&request.todo_id],
            Todo::from_row,
        )
        .optional()?;
    let reference: i64 = transaction.query_row(
        "SELECT coalesce(max(sequence),0) FROM object_changes",
        [],
        |r| r.get(0),
    )?;
    let mut effect = request.apply(current.as_ref());
    if let Ok(todo) = &effect
        && (todo.deleted
            || current.as_ref().is_none_or(|previous| {
                todo.relations != previous.relations || todo.source != previous.source
            }))
        && let Some(code) = super::relations::live_todo_error(transaction, todo)?
    {
        effect = Err(code);
    }
    let reply = match effect {
        Ok(todo) => {
            let sequence = store(transaction, &device.receipt_namespace, &todo)?;
            Reply::ok(json!({"todo":todo,"sequence":sequence}))
        }
        Err(code @ ("invalid_completion_time" | "invalid_todo_plans")) => {
            return Err(ApiError::bad_request(code));
        }
        Err("version_exhausted") => return Err(ApiError::conflict("version_exhausted")),
        Err(code) => Reply::conflict(json!({"error": code, "current": current})),
    };
    transaction.execute(
        "INSERT INTO todo_requests(receipt_namespace,request_id,request_json,response_status,response_json,reference_sequence) VALUES(?1,?2,?3,?4,?5,?6)",
        (&device.receipt_namespace, &request.request_id, canonical, reply.status.as_u16(), reply.body.to_string(), reference),
    )?;
    Ok(reply)
}
