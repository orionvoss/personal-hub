//! Read-only composition of events, recurring instances and todo projections.
use super::{Search, dates, events::Event};
use crate::core::http::{ApiError, Reply};
use rusqlite::Transaction;
use serde::Deserialize;
use serde_json::{Value, json};

const RANGE_MAX_DAYS: i64 = 366;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Range {
    pub(crate) start_date: String,
    pub(crate) end_date: String,
    pub(crate) time_zone: String,
    pub(crate) categories: Option<String>,
    pub(crate) q: Option<String>,
}

struct Categories {
    events: bool,
    plans: bool,
    deadlines: bool,
}
impl Categories {
    fn parse(value: Option<&str>) -> Result<Self, ApiError> {
        let Some(value) = value else {
            return Ok(Self {
                events: true,
                plans: true,
                deadlines: true,
            });
        };
        let mut result = Self {
            events: false,
            plans: false,
            deadlines: false,
        };
        if value == "none" {
            return Ok(result);
        }
        if value.len() > 64 {
            return Err(ApiError::bad_request("invalid_categories"));
        }
        for part in value.split(',') {
            let target = match part {
                "events" => &mut result.events,
                "todo_plans" => &mut result.plans,
                "todo_deadlines" => &mut result.deadlines,
                _ => return Err(ApiError::bad_request("invalid_categories")),
            };
            if *target {
                return Err(ApiError::bad_request("invalid_categories"));
            }
            *target = true;
        }
        Ok(result)
    }
}
pub(super) fn list(tx: &Transaction<'_>, range: Range) -> Result<Reply, ApiError> {
    let start = dates::date(&range.start_date).map_err(ApiError::bad_request)?;
    let end = dates::date(&range.end_date).map_err(ApiError::bad_request)?;
    if !(1..=RANGE_MAX_DAYS).contains(&(end - start).num_days()) {
        return Err(ApiError::bad_request("invalid_date_range"));
    }
    let categories = Categories::parse(range.categories.as_deref())?;
    let search = Search::new(range.q.as_deref()).map_err(ApiError::bad_request)?;
    let tz = dates::zone(&range.time_zone).map_err(ApiError::bad_request)?;
    let from = dates::midnight(start, tz).map_err(ApiError::bad_request)?;
    let until = dates::midnight(end, tz).map_err(ApiError::bad_request)?;
    let mut events: Vec<Value> = Vec::new();
    // Match all SQL predicates before LIMIT, including the literal keyword.
    // Disabled categories do not read rows or expand any recurring positions.
    if categories.events {
        let singles = tx.prepare("SELECT id,version,deleted,data FROM events WHERE deleted=0 AND (
            (json_extract(data,'$.time.type')='timed' AND json_extract(data,'$.time.start_at')<?2 AND json_extract(data,'$.time.end_at')>?1)
            OR (json_extract(data,'$.time.type')='instant' AND json_extract(data,'$.time.at')>=?1 AND json_extract(data,'$.time.at')<?2)
            OR (json_extract(data,'$.time.type')='date' AND json_extract(data,'$.time.date')>=?3 AND json_extract(data,'$.time.date')<?4)
            OR (json_extract(data,'$.time.type')='all_day' AND json_extract(data,'$.time.start_date')<?4 AND json_extract(data,'$.time.end_date')>?3))
            AND (instr(lower(json_extract(data,'$.title')),?5)>0
              OR instr(lower(coalesce(json_extract(data,'$.description'),'')),?5)>0
              OR instr(lower(coalesce(json_extract(data,'$.location'),'')),?5)>0)
            ORDER BY CASE json_extract(data,'$.time.type') WHEN 'all_day' THEN 0 WHEN 'date' THEN 0 ELSE 1 END,
            coalesce(json_extract(data,'$.time.start_date'),json_extract(data,'$.time.date'),json_extract(data,'$.time.start_at'),json_extract(data,'$.time.at')) COLLATE BINARY,id COLLATE BINARY LIMIT 10001")?
            .query_map((&from,&until,&range.start_date,&range.end_date,search.text()),Event::from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if singles.len() > 10_000 {
            return Err(ApiError::bad_request("recurrence_query_limit"));
        }
        events = singles
            .into_iter()
            .map(|e| serde_json::to_value(e).map_err(|_| ApiError::internal()))
            .collect::<Result<_, _>>()?;
        events.extend(super::recurrence::instances(
            tx,
            &range.start_date,
            &range.end_date,
            &from,
            &until,
            &search,
        )?);
        if events.len() > 10_000 {
            return Err(ApiError::bad_request("recurrence_query_limit"));
        }
        events.sort_by(|a, b| {
            let key = |v: &Value| {
                let t = &v["data"]["time"];
                (
                    if t["type"] == "all_day" || t["type"] == "date" {
                        0
                    } else {
                        1
                    },
                    t["start_date"]
                        .as_str()
                        .or(t["date"].as_str())
                        .or(t["start_at"].as_str())
                        .or(t["at"].as_str())
                        .unwrap_or("")
                        .to_owned(),
                    v["id"].as_str().unwrap_or("").to_owned(),
                )
            };
            key(a).cmp(&key(b))
        });
    }
    let todos = if categories.deadlines {
        super::todos::range(
            tx,
            &range.start_date,
            &range.end_date,
            &from,
            &until,
            &range.time_zone,
            &search,
        )?
    } else {
        vec![]
    };
    let todo_plans = if categories.plans {
        super::todos::plan_range(
            tx,
            &range.start_date,
            &range.end_date,
            &from,
            &until,
            &search,
        )?
    } else {
        vec![]
    };
    let todo_occurrences = if categories.deadlines {
        super::todo_series::occurrences(
            tx,
            &super::todo_series::Range {
                start_date: range.start_date.clone(),
                end_date: range.end_date.clone(),
                q: range.q.clone(),
                project_id: None,
                parent_id: None,
            },
        )?
    } else {
        vec![]
    };
    if events.len() + todos.len() + todo_plans.len() + todo_occurrences.len() > 10_000 {
        return Err(ApiError::bad_request("calendar_query_limit"));
    }
    // Preserve the original default response and ordering, including empty arrays.
    Ok(Reply::ok(
        json!({"events":events,"todos":todos,"todo_plans":todo_plans,"todo_occurrences":todo_occurrences,
        "start_date":range.start_date,"end_date":range.end_date,"time_zone":range.time_zone}),
    ))
}
