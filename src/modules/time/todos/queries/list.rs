//! Direct reads and status/due/plan lists, including virtual recurring entries.
use super::{bounded, sort};
use crate::{
    core::{
        http::{ApiError, Reply},
        identity::valid_id,
    },
    modules::time::{
        dates,
        todos::model::{Due, List, PlanFilter, Status, Todo},
    },
};
use chrono::{DateTime, Utc};
use rusqlite::{OptionalExtension, Transaction};
use serde_json::json;
use std::time::SystemTime;
pub(in crate::modules::time::todos) fn read(
    tx: &Transaction<'_>,
    id: &str,
) -> Result<Reply, ApiError> {
    if !valid_id(id) {
        return Err(ApiError::bad_request("invalid_todo_id"));
    }
    let todo = tx.query_row(
        "SELECT id,version,deleted,title,completed,deadline,plan,relations,extra_plans,completed_at,source,skipped FROM todos WHERE id=?1 AND deleted=0",
        [id], Todo::from_row,
    ).optional()?.ok_or_else(|| ApiError::not_found("todo_not_found"))?;
    Ok(Reply::ok(json!({"todo": todo})))
}

pub(in crate::modules::time::todos) fn list(
    tx: &Transaction<'_>,
    query: List,
) -> Result<Reply, ApiError> {
    // Clock is sampled only here, after authorization, once for the whole query.
    super::list_at(tx, query, DateTime::<Utc>::from(SystemTime::now()))
}

pub(in crate::modules::time::todos) fn list_at(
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
        let mut range = crate::modules::time::todo_series::Range {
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
            crate::modules::time::todo_series::occurrences(tx, &range)?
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
            "((json_extract(plan,'$.start_at')<?5 AND json_extract(plan,'$.end_at')>?4) OR EXISTS(SELECT 1 FROM json_each(extra_plans) WHERE json_extract(value,'$.start_at')<?5 AND json_extract(value,'$.end_at')>?4))"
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
        todos.sort_by_cached_key(|todo| {
            let plan = todo
                .plan
                .iter()
                .chain(&todo.extra_plans)
                .filter(|p| p.start_at < until && p.end_at > from)
                .min_by_key(|p| (&p.start_at, &p.end_at))
                .expect("plan predicate");
            (plan.start_at.clone(), plan.end_at.clone(), todo.id.clone())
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
