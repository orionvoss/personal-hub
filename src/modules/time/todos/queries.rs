//! Todo row decoding, status/due/plan list queries, and calendar projections.
use super::{Deadline, Due, List, Plan, PlanFilter, Status, Todo};
use crate::{
    core::{
        http::{ApiError, Reply},
        identity::valid_id,
    },
    modules::time::{Search, dates, todo_series},
};
use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use rusqlite::{OptionalExtension, Row, Transaction};
use serde_json::{Value, json};
use std::time::SystemTime;

const RESULT_LIMIT: usize = 10_000;
fn bounded(todos: Vec<Todo>) -> Result<Vec<Todo>, ApiError> {
    if todos.len() > RESULT_LIMIT {
        return Err(ApiError::bad_request("todo_query_limit"));
    }
    Ok(todos)
}

// Compute once per row, not inside O(n log n) comparisons. UTC strings keep
// nanoseconds; display-zone dates only group results, never change identity.
fn sort(todos: &mut [Todo], tz: Tz) {
    todos.sort_by_cached_key(|todo| {
        let (day, kind, at) = match &todo.deadline {
            Some(Deadline::Date { date }) => (date.clone(), 0, String::new()),
            Some(Deadline::Instant { at, .. }) => (
                dates::instant(at)
                    .expect("validated deadline")
                    .with_timezone(&tz)
                    .date_naive()
                    .to_string(),
                1,
                at.clone(),
            ),
            None => ("9999-99-99".to_owned(), 2, String::new()),
        };
        (day, kind, at, todo.id.clone())
    });
}

impl Todo {
    pub(crate) fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let encoded: Option<String> = row.get(5)?;
        let deadline = encoded
            .map(|s| {
                serde_json::from_str(&s).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        5,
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
            title: row.get(3)?,
            completed: row.get(4)?,
            extra_plans: row
                .get::<_, Option<String>>(8)?
                .map(|s| serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery))
                .transpose()?
                .unwrap_or_default(),
            completed_at: row.get(9)?,
            source: row
                .get::<_, Option<String>>(10)?
                .map(|s| serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery))
                .transpose()?,
            skipped: row.get::<_, Option<bool>>(11)?.unwrap_or(false),
            deadline,
            relations: row
                .get::<_, Option<String>>(7)?
                .map(|s| serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery))
                .transpose()?,
            plan: row
                .get::<_, Option<String>>(6)?
                .map(|s| {
                    serde_json::from_str(&s).map_err(|e| {
                        rusqlite::Error::FromSqlConversionFailure(
                            6,
                            rusqlite::types::Type::Text,
                            Box::new(e),
                        )
                    })
                })
                .transpose()?,
        })
    }
}

pub(super) fn read(tx: &Transaction<'_>, id: &str) -> Result<Reply, ApiError> {
    if !valid_id(id) {
        return Err(ApiError::bad_request("invalid_todo_id"));
    }
    let todo = tx.query_row(
        "SELECT id,version,deleted,title,completed,deadline,plan,relations,extra_plans,completed_at,source,skipped FROM todos WHERE id=?1 AND deleted=0",
        [id], Todo::from_row,
    ).optional()?.ok_or_else(|| ApiError::not_found("todo_not_found"))?;
    Ok(Reply::ok(json!({"todo": todo})))
}

pub(super) fn list(tx: &Transaction<'_>, query: List) -> Result<Reply, ApiError> {
    // Clock is sampled only here, after authorization, once for the whole query.
    list_at(tx, query, DateTime::<Utc>::from(SystemTime::now()))
}

pub(super) fn list_at(
    tx: &Transaction<'_>,
    query: List,
    as_of: DateTime<Utc>,
) -> Result<Reply, ApiError> {
    if query.project_id.as_deref().is_some_and(|id| !valid_id(id))
        || query.parent_id.as_deref().is_some_and(|id| !valid_id(id))
    {
        return Err(ApiError::bad_request("invalid_todo_filter"));
    }
    let skipped_filter = match query.status {
        Status::All => None,
        Status::Skipped => Some(true),
        _ => Some(false),
    };
    let occurrences = if query.include_recurring {
        let start_date = query
            .start_date
            .clone()
            .ok_or_else(|| ApiError::bad_request("recurring_range_required"))?;
        let end_date = query
            .end_date
            .clone()
            .ok_or_else(|| ApiError::bad_request("recurring_range_required"))?;
        let mut range = todo_series::Range {
            start_date,
            end_date,
            q: None,
            project_id: query.project_id.clone(),
            parent_id: query.parent_id.clone(),
        };
        // Validate the requested window even when its filters exclude every
        // virtual item. Only visible dates need recurrence expansion.
        let (mut start, mut end) = range.bounds()?;
        let excluded = matches!(query.status, Status::Completed | Status::Skipped)
            || matches!(query.plan, Some(PlanFilter::Today))
            || matches!(query.due, Some(Due::None));
        if let Some(due) = query.due {
            let zone = query
                .time_zone
                .as_deref()
                .ok_or_else(|| ApiError::bad_request("time_zone_required"))?;
            let today = as_of
                .with_timezone(&dates::zone(zone).map_err(ApiError::bad_request)?)
                .date_naive();
            match due {
                Due::Today => {
                    start = start.max(today);
                    end = end.min(
                        today
                            .succ_opt()
                            .ok_or_else(|| ApiError::bad_request("invalid_date_range"))?,
                    );
                }
                Due::Overdue => end = end.min(today),
                Due::Future => {
                    start = start.max(
                        today
                            .succ_opt()
                            .ok_or_else(|| ApiError::bad_request("invalid_date_range"))?,
                    );
                }
                Due::All | Due::None => {}
            }
        }
        let entries = if excluded || start >= end {
            Vec::new()
        } else {
            range.start_date = start.to_string();
            range.end_date = end.to_string();
            todo_series::occurrences(tx, &range)?
        };
        Some(entries)
    } else {
        if query.start_date.is_some() || query.end_date.is_some() {
            return Err(ApiError::bad_request("recurring_range_requires_flag"));
        }
        None
    };
    let Some(zone) = query.time_zone else {
        if query.due.is_some() || query.plan.is_some() {
            return Err(ApiError::bad_request("time_zone_required"));
        }
        // Retain the old status-only ID ordering and response shape.
        let todos = tx.prepare(
            "SELECT id,version,deleted,title,completed,deadline,plan,relations,extra_plans,completed_at,source,skipped FROM todos
             WHERE deleted=0 AND (?1 IS NULL OR completed=?1) AND (?8 IS NULL OR coalesce(skipped,0)=?8) AND (?2 IS NULL OR json_extract(relations,'$.primary_project_id')=?2 OR EXISTS(SELECT 1 FROM json_each(relations,'$.project_ids') WHERE value=?2)) AND (?3 IS NULL OR json_extract(relations,'$.parent_id')=?3) ORDER BY id COLLATE BINARY LIMIT 10001"
        )?.query_map(rusqlite::params![query.status.completed(),query.project_id,query.parent_id, rusqlite::types::Value::Null, rusqlite::types::Value::Null, rusqlite::types::Value::Null, rusqlite::types::Value::Null, skipped_filter], Todo::from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        let mut body = json!({"todos":bounded(todos)?});
        if let Some(entries) = occurrences {
            body["occurrences"] = json!(entries);
        }
        return Ok(Reply::ok(body));
    };
    let tz = dates::zone(&zone).map_err(ApiError::bad_request)?;
    let today = as_of.with_timezone(&tz).date_naive();
    let due = query.due.unwrap_or(Due::All);
    // A date-only classification needs no midnight conversion, even on a
    // civil day whose local midnight was skipped. Timed candidates retain
    // the explicit IANA boundary rejection used by calendar range queries.
    // Only candidates in this list's scope can require instant boundaries.
    let has_instants = matches!(due, Due::Today | Due::Future) && tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM todos WHERE deleted=0
         AND (?1 IS NULL OR completed=?1) AND (?2 IS NULL OR coalesce(skipped,0)=?2)
         AND (?3 IS NULL OR json_extract(relations,'$.primary_project_id')=?3 OR EXISTS(SELECT 1 FROM json_each(relations,'$.project_ids') WHERE value=?3))
         AND (?4 IS NULL OR json_extract(relations,'$.parent_id')=?4)
         AND (NOT ?5 OR plan IS NULL)
         AND json_extract(deadline,'$.type')='instant')",
        rusqlite::params![query.status.completed(), skipped_filter, query.project_id, query.parent_id, matches!(query.plan, Some(PlanFilter::None))],
        |row| row.get::<_, bool>(0),
    )?;
    let planned_today = matches!(query.plan, Some(PlanFilter::Today));
    let (from, until) = if has_instants || planned_today {
        let tomorrow = today
            .succ_opt()
            .filter(|d| d.to_string().len() == 10)
            .ok_or_else(|| ApiError::bad_request("invalid_date_range"))?;
        (
            dates::midnight(today, tz).map_err(ApiError::bad_request)?,
            dates::midnight(tomorrow, tz).map_err(ApiError::bad_request)?,
        )
    } else {
        (String::new(), String::new())
    };
    // Today's timed overdue items deliberately match both Today and Overdue.
    // Completion never destroys deadlines, but excludes the actionable overdue set.
    let predicate = match due {
        Due::All => "1",
        Due::None => "deadline IS NULL",
        Due::Today => {
            "(json_extract(deadline,'$.date')=?2 OR (json_extract(deadline,'$.at')>=?4 AND json_extract(deadline,'$.at')<?5))"
        }
        Due::Future => "(json_extract(deadline,'$.date')>?2 OR json_extract(deadline,'$.at')>=?5)",
        Due::Overdue => {
            "(completed=0 AND coalesce(skipped,0)=0 AND (json_extract(deadline,'$.date')<?2 OR json_extract(deadline,'$.at')<=?3))"
        }
    };
    let plan_predicate = match query.plan.unwrap_or(PlanFilter::All) {
        PlanFilter::All => "1",
        PlanFilter::None => "plan IS NULL",
        PlanFilter::Today => {
            "(json_extract(plan,'$.date')=?2 OR (json_extract(plan,'$.start_at')<?5 AND json_extract(plan,'$.end_at')>?4) OR EXISTS(SELECT 1 FROM json_each(extra_plans) WHERE json_extract(value,'$.start_at')<?5 AND json_extract(value,'$.end_at')>?4))"
        }
    };
    let sql = format!("SELECT id,version,deleted,title,completed,deadline,plan,relations,extra_plans,completed_at,source,skipped FROM todos
        WHERE deleted=0 AND (?1 IS NULL OR completed=?1) AND (?8 IS NULL OR coalesce(skipped,0)=?8) AND ({predicate}) AND ({plan_predicate}) AND (?6 IS NULL OR json_extract(relations,'$.primary_project_id')=?6 OR EXISTS(SELECT 1 FROM json_each(relations,'$.project_ids') WHERE value=?6)) AND (?7 IS NULL OR json_extract(relations,'$.parent_id')=?7) ORDER BY id COLLATE BINARY LIMIT 10001");
    let mut statement = tx.prepare(&sql)?;
    // Predicates use different numbered parameters; bind each name only when present.
    for (name, value) in [
        (
            "?1",
            query
                .status
                .completed()
                .map(i64::from)
                .map(rusqlite::types::Value::Integer)
                .unwrap_or(rusqlite::types::Value::Null),
        ),
        (
            "?8",
            skipped_filter
                .map(i64::from)
                .map(rusqlite::types::Value::Integer)
                .unwrap_or(rusqlite::types::Value::Null),
        ),
        ("?2", today.to_string().into()),
        ("?3", dates::utc(as_of).into()),
        ("?4", from.clone().into()),
        ("?5", until.clone().into()),
        (
            "?6",
            query
                .project_id
                .map(Into::into)
                .unwrap_or(rusqlite::types::Value::Null),
        ),
        (
            "?7",
            query
                .parent_id
                .map(Into::into)
                .unwrap_or(rusqlite::types::Value::Null),
        ),
    ] {
        if let Some(index) = statement.parameter_index(name)? {
            statement.raw_bind_parameter(index, value)?;
        }
    }
    let mut todos = bounded(
        statement
            .raw_query()
            .mapped(Todo::from_row)
            .collect::<rusqlite::Result<Vec<_>>>()?,
    )?;
    if planned_today {
        let day = today.to_string();
        todos.sort_by_cached_key(|todo| {
            let slot = todo
                .plan
                .iter()
                .chain(&todo.extra_plans)
                .filter_map(|plan| match plan {
                    Plan::AllDay { date } if *date == day => Some(("", "")),
                    Plan::Timed {
                        start_at, end_at, ..
                    } if *start_at < until && *end_at > from => {
                        Some((start_at.as_str(), end_at.as_str()))
                    }
                    _ => None,
                })
                .min()
                .expect("plan predicate");
            (slot.0.to_owned(), slot.1.to_owned(), todo.id.clone())
        });
    } else {
        sort(&mut todos, tz);
    }
    let mut body = json!({
        "todos": todos,
        "reference": {"as_of": dates::utc(as_of), "today": today.to_string(), "time_zone": zone}
    });
    if let Some(entries) = occurrences {
        body["occurrences"] = json!(entries);
    }
    Ok(Reply::ok(body))
}

pub(crate) fn range(
    tx: &Transaction<'_>,
    start: &str,
    end: &str,
    from: &str,
    until: &str,
    time_zone: &str,
    search: &Search,
) -> Result<Vec<Todo>, ApiError> {
    let todos = tx
        .prepare(
            "SELECT id,version,deleted,title,completed,deadline,plan,relations,extra_plans,completed_at,source,skipped FROM todos WHERE deleted=0 AND (
            (json_extract(deadline,'$.date')>=?1 AND json_extract(deadline,'$.date')<?2)
            OR (json_extract(deadline,'$.at')>=?3 AND json_extract(deadline,'$.at')<?4))
            AND instr(lower(title),?5)>0
         ORDER BY id COLLATE BINARY LIMIT 10001",
        )?
        .query_map((start, end, from, until, search.text()), Todo::from_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut todos = bounded(todos)?;
    sort(
        &mut todos,
        dates::zone(time_zone).map_err(ApiError::bad_request)?,
    );
    Ok(todos)
}

// Each matched execution slot is one projection; all slots still refer to the
// same complete todo authority. Slot ordinal is not a second entity identity.
pub(crate) fn plan_range(
    tx: &Transaction<'_>,
    start: &str,
    end: &str,
    from: &str,
    until: &str,
    search: &Search,
) -> Result<Vec<Value>, ApiError> {
    let todos = tx.prepare(
        "SELECT id,version,deleted,title,completed,deadline,plan,relations,extra_plans,completed_at,source,skipped FROM todos
         WHERE deleted=0 AND ((json_extract(plan,'$.date')>=?4 AND json_extract(plan,'$.date')<?5)
         OR (json_extract(plan,'$.start_at')<?2 AND json_extract(plan,'$.end_at')>?1)
         OR EXISTS(SELECT 1 FROM json_each(extra_plans) WHERE json_extract(value,'$.start_at')<?2 AND json_extract(value,'$.end_at')>?1))
         AND instr(lower(title),?3)>0
         ORDER BY json_extract(plan,'$.start_at') COLLATE BINARY, json_extract(plan,'$.end_at') COLLATE BINARY, id COLLATE BINARY LIMIT 10001"
    )?.query_map((from, until, search.text(), start, end), Todo::from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    let mut projections = Vec::new();
    for todo in bounded(todos)? {
        for (index, plan) in todo.plan.iter().chain(&todo.extra_plans).enumerate() {
            let overlaps = match plan {
                Plan::AllDay { date } => (start..end).contains(&date.as_str()),
                Plan::Timed {
                    start_at, end_at, ..
                } => start_at.as_str() < until && end_at.as_str() > from,
            };
            if !overlaps {
                continue;
            }
            let mut projection = serde_json::to_value(&todo).map_err(|_| ApiError::internal())?;
            projection["plan_index"] = json!(index);
            projection["execution_plan"] = json!(plan);
            projections.push(projection);
            if projections.len() > RESULT_LIMIT {
                return Err(ApiError::bad_request("todo_query_limit"));
            }
        }
    }
    projections.sort_by(|a, b| projection_key(a).cmp(&projection_key(b)));
    Ok(projections)
}

fn projection_key(value: &Value) -> (&str, &str, &str, u64) {
    (
        value["execution_plan"]["start_at"]
            .as_str()
            .or_else(|| value["execution_plan"]["date"].as_str())
            .unwrap_or(""),
        value["execution_plan"]["end_at"].as_str().unwrap_or(""),
        value["id"].as_str().unwrap_or(""),
        value["plan_index"].as_u64().unwrap_or(0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn time_query_plan_projection_order_reuses_borrowed_sort_keys() {
        let input: Vec<Value> = (0..1024)
            .map(|i| {
                let key = (i * 73) % 1024;
                json!({
                    "id":format!("todo-{:03}", key / 64),
                    "plan_index":key % 4,
                    "execution_plan":{
                        "start_at":format!("2026-11-10T{:02}:00:00.000000000Z", key % 16),
                        "end_at":format!("2026-11-10T{:02}:{:02}:00.000000000Z", key % 16, 1 + (key / 16) % 4),
                    },
                    "input_order":i,
                })
            })
            .collect();
        let mut legacy = input.clone();
        let old_comparisons = Cell::new(0_usize);
        legacy.sort_by(|a, b| {
            old_comparisons.set(old_comparisons.get() + 1);
            let key = |v: &Value| {
                (
                    v["execution_plan"]["start_at"]
                        .as_str()
                        .unwrap_or("")
                        .to_owned(),
                    v["execution_plan"]["end_at"]
                        .as_str()
                        .unwrap_or("")
                        .to_owned(),
                    v["id"].as_str().unwrap_or("").to_owned(),
                    v["plan_index"].as_u64().unwrap_or(0),
                )
            };
            key(a).cmp(&key(b))
        });
        let mut borrowed = input;
        let new_comparisons = Cell::new(0_usize);
        borrowed.sort_by(|a, b| {
            new_comparisons.set(new_comparisons.get() + 1);
            projection_key(a).cmp(&projection_key(b))
        });
        assert_eq!(borrowed, legacy);
        assert_eq!(new_comparisons.get(), old_comparisons.get());
        eprintln!(
            "plan projections=1024 comparisons={}; comparator-owned String creations={} -> 0 (all three key strings are nonempty)",
            old_comparisons.get(),
            old_comparisons.get() * 6,
        );
    }
}
