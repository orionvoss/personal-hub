//! Calendar deadline rows and individual execution-slot projections.
use super::{RESULT_LIMIT, bounded, sort};
use crate::{
    core::http::ApiError,
    modules::time::{dates, search::Search, todos::model::Todo},
};
use rusqlite::Transaction;
use serde_json::{Value, json};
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
    from: &str,
    until: &str,
    search: &Search,
) -> Result<Vec<Value>, ApiError> {
    let todos = tx.prepare(
        "SELECT id,version,deleted,title,completed,deadline,plan,relations,extra_plans,completed_at,source,skipped FROM todos
         WHERE deleted=0 AND ((json_extract(plan,'$.start_at')<?2 AND json_extract(plan,'$.end_at')>?1)
         OR EXISTS(SELECT 1 FROM json_each(extra_plans) WHERE json_extract(value,'$.start_at')<?2 AND json_extract(value,'$.end_at')>?1))
         AND instr(lower(title),?3)>0
         ORDER BY json_extract(plan,'$.start_at') COLLATE BINARY, json_extract(plan,'$.end_at') COLLATE BINARY, id COLLATE BINARY LIMIT 10001"
    )?.query_map((from, until, search.text()), Todo::from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    let mut projections = Vec::new();
    for todo in bounded(todos)? {
        for (index, plan) in todo.plan.iter().chain(&todo.extra_plans).enumerate() {
            if plan.start_at.as_str() >= until || plan.end_at.as_str() <= from {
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
    projections.sort_by(|a, b| {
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
    Ok(projections)
}
