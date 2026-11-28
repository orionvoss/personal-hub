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
    identity::{Device, Scope},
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
    // Preserve the exact pre-deadline snapshot shape when absent. Receipts are
    // replayed from their stored response, never reconstructed from authority.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) deadline: Option<Deadline>,
    // Absence preserves all schema 5-8 snapshot and receipt shapes.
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
#[serde(deny_unknown_fields)]
pub(crate) struct Plan {
    pub(crate) start_at: String,
    pub(crate) end_at: String,
    pub(crate) time_zone: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Deadline {
    Date { date: String },
    Instant { at: String, time_zone: String },
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Mutation {
    pub(crate) request_id: String,
    pub(crate) todo_id: String,
    pub(crate) base_version: i64,
    pub(crate) operation: Operation,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Operation {
    SetSkipped {
        skipped: bool,
    },
    SetRecurringDetails {
        title: String,
        deadline: Option<Deadline>,
        plan: Option<Plan>,
        extra_plans: Vec<Plan>,
        completed: bool,
        completed_at: Option<String>,
        relations: Option<Relations>,
        skipped: bool,
    },
    CreateScheduled {
        title: String,
        deadline: Option<Deadline>,
        plan: Option<Plan>,
        extra_plans: Vec<Plan>,
        completed: bool,
        completed_at: Option<String>,
        relations: Option<Relations>,
    },
    SetScheduledDetails {
        title: String,
        deadline: Option<Deadline>,
        plan: Option<Plan>,
        extra_plans: Vec<Plan>,
        completed: bool,
        completed_at: Option<String>,
        relations: Option<Relations>,
    },
    CreateOrganized {
        title: String,
        deadline: Option<Deadline>,
        plan: Option<Plan>,
        relations: Relations,
    },
    SetRelations {
        relations: Option<Relations>,
    },
    SetOrganizedDetails {
        title: String,
        deadline: Option<Deadline>,
        completed: bool,
        plan: Option<Plan>,
        relations: Option<Relations>,
    },
    // Legacy tags and field order must not change.
    Create {
        title: String,
    },
    SetTitle {
        title: String,
    },
    SetCompleted {
        completed: bool,
    },
    Delete {},
    CreateWithDeadline {
        title: String,
        deadline: Deadline,
    },
    SetDeadline {
        deadline: Option<Deadline>,
    },
    SetDetails {
        title: String,
        deadline: Option<Deadline>,
        completed: bool,
    },
    CreateWithPlan {
        title: String,
        deadline: Option<Deadline>,
        plan: Plan,
    },
    SetPlan {
        plan: Option<Plan>,
    },
    SetPlannedDetails {
        title: String,
        deadline: Option<Deadline>,
        completed: bool,
        plan: Option<Plan>,
    },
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

fn local_candidate(base: &serde_json::Value, command: &serde_json::Value) -> serde_json::Value {
    let mut local = crate::core::sync::conflicts::base_candidate("todo_id", base, command);
    let op = &command["operation"];
    if op["type"].as_str() == Some("delete") {
        local["deleted"] = json!(true);
        local["title"] = serde_json::Value::Null;
        local["completed"] = serde_json::Value::Null;
        let obj = local.as_object_mut().unwrap();
        for key in [
            "deadline",
            "plan",
            "relations",
            "extra_plans",
            "completed_at",
            "skipped",
        ] {
            obj.remove(key);
        }
        return local;
    }
    for name in [
        "title",
        "completed",
        "deadline",
        "plan",
        "relations",
        "extra_plans",
        "completed_at",
        "skipped",
    ] {
        if let Some(value) = op.get(name) {
            if (value.is_null()
                && matches!(name, "deadline" | "plan" | "relations" | "completed_at"))
                || (name == "extra_plans" && value.as_array().is_some_and(Vec::is_empty))
                || (name == "skipped" && value.as_bool() == Some(false))
            {
                local.as_object_mut().unwrap().remove(name);
            } else {
                local[name] = value.clone();
            }
        }
    }
    if local.get("completed").is_none() {
        local["completed"] = json!(false);
    }
    if local["completed"] == false {
        local.as_object_mut().unwrap().remove("completed_at");
    }
    if op.get("plan").is_some_and(serde_json::Value::is_null) {
        local.as_object_mut().unwrap().remove("extra_plans");
    }
    local
}

pub(crate) const SYNC_ENTITY: crate::core::sync::EntityAdapter = crate::core::sync::EntityAdapter {
    entity_type: "todo",
    scope: Scope::Time,
    min_schema: 5,
    sync_id_column: "todo_id",
    command_id_field: "todo_id",
    request_table: "todo_requests",
    sync_columns: &[
        (5, "todo_id"),
        (5, "title"),
        (5, "completed"),
        (8, "deadline"),
        (9, "plan"),
        (15, "relations"),
        (16, "todo_extra_plans"),
        (16, "todo_completed_at"),
        (17, "todo_source"),
        (17, "todo_skipped"),
    ],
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
        scope: Scope::Time,
        exact_sql: "SELECT id,'todo',json_object('title',title,'completed',completed) FROM todos WHERE deleted=0 AND id=?1 AND (?2='' OR instr(lower(title),?2)>0) ORDER BY id COLLATE BINARY LIMIT ?3",
        list_sql: "SELECT id,'todo',json_object('title',title,'completed',completed) FROM todos WHERE deleted=0 AND ?1 IS NULL AND (?2='' OR instr(lower(title),?2)>0) ORDER BY id COLLATE BINARY LIMIT ?3",
        project: search_project,
    };

// Shared only with recurring-task materialization; the caller owns its receipt.
pub(crate) fn store(tx: &Transaction<'_>, device_id: &str, todo: &Todo) -> Result<i64, ApiError> {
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
    tx.execute("INSERT INTO sync_changes(entity_type,todo_id,version,deleted,title,completed,device_id,deadline,plan,relations,todo_extra_plans,todo_completed_at,todo_source,todo_skipped) VALUES('todo',?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
        rusqlite::params![todo.id,todo.version,todo.deleted,todo.title,todo.completed,device_id,deadline,plan,relations,extra_plans,todo.completed_at,source,skipped])?;
    Ok(tx.last_insert_rowid())
}

fn mutate(
    transaction: &Transaction<'_>,
    device: Device,
    mut request: Mutation,
) -> Result<Reply, ApiError> {
    device.sync_scope.check(Scope::Time)?;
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
            "SELECT id, version, deleted, title, completed, deadline, plan, relations, extra_plans, completed_at, source, skipped FROM todos WHERE id=?1",
            [&request.todo_id],
            Todo::from_row,
        )
        .optional()?;
    let reference: i64 = transaction.query_row(
        "SELECT coalesce(max(sequence),0) FROM sync_changes",
        [],
        |r| r.get(0),
    )?;
    let effect = request.apply(current.as_ref());
    let effect = match effect {
        Ok(todo) if request.organized() || matches!(request.operation, Operation::Delete {}) => {
            let completion_only =
                matches!(request.operation, Operation::SetScheduledDetails { .. })
                    && current.as_ref().is_some_and(|previous| {
                        todo.completed != previous.completed
                            && todo.title == previous.title
                            && todo.deadline == previous.deadline
                            && todo.plan == previous.plan
                            && todo.extra_plans == previous.extra_plans
                            && todo.relations == previous.relations
                            && todo.source == previous.source
                            && todo.skipped == previous.skipped
                    });
            if completion_only {
                Ok(todo)
            } else {
                super::relations::Graph::load(transaction)?
                    .check_todo(&todo)
                    .map(|()| todo)
            }
        }
        outcome => outcome,
    };
    let reply = match effect {
        Ok(todo) => {
            let sequence = store(transaction, &device.device_id, &todo)?;
            Reply::ok(json!({"todo":todo,"sequence":sequence}))
        }
        Err("version_exhausted") => return Err(ApiError::conflict("version_exhausted")),
        Err(code) => Reply::conflict(json!({"error": code, "current": current})),
    };
    crate::core::sync::conflicts::capture(
        transaction,
        &device.device_id,
        &SYNC_ENTITY,
        &canonical,
        &reply,
    )?;
    transaction.execute(
        "INSERT INTO todo_requests(device_id,request_id,request_json,response_status,response_json,reference_sequence) VALUES(?1,?2,?3,?4,?5,?6)",
        (&device.device_id, &request.request_id, canonical, reply.status.as_u16(), reply.body.to_string(), reference),
    )?;
    Ok(reply)
}
