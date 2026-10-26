use super::{
    model::{Event, Range},
    rules::RANGE_MAX_DAYS,
};
use crate::{
    core::{
        http::{ApiError, Reply},
        identity::valid_id,
    },
    modules::time::{dates, search::Search},
};
use rusqlite::{OptionalExtension, Row, Transaction};
use serde_json::{Value, json};

impl Event {
    pub(crate) fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let encoded: Option<String> = row.get(3)?;
        let data = encoded
            .map(|s| {
                serde_json::from_str(&s).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        3,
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
            data,
        })
    }
}
pub(super) fn read(tx: &Transaction<'_>, id: &str) -> Result<Reply, ApiError> {
    if !valid_id(id) {
        return Err(ApiError::bad_request("invalid_event_id"));
    }
    let event = tx
        .query_row(
            "SELECT id,version,deleted,data FROM events WHERE id=?1 AND deleted=0",
            [id],
            Event::from_row,
        )
        .optional()?
        .ok_or_else(|| ApiError::not_found("event_not_found"))?;
    Ok(Reply::ok(json!({"event":event})))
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
            OR (json_extract(data,'$.time.type')='all_day' AND json_extract(data,'$.time.start_date')<?4 AND json_extract(data,'$.time.end_date')>?3))
            AND (instr(lower(json_extract(data,'$.title')),?5)>0
              OR instr(lower(coalesce(json_extract(data,'$.description'),'')),?5)>0
              OR instr(lower(coalesce(json_extract(data,'$.location'),'')),?5)>0)
            ORDER BY CASE json_extract(data,'$.time.type') WHEN 'all_day' THEN 0 ELSE 1 END,
            coalesce(json_extract(data,'$.time.start_date'),json_extract(data,'$.time.start_at')) COLLATE BINARY,id COLLATE BINARY LIMIT 10001")?
            .query_map((&from,&until,&range.start_date,&range.end_date,search.text()),Event::from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if singles.len() > 10_000 {
            return Err(ApiError::bad_request("recurrence_query_limit"));
        }
        events = singles
            .into_iter()
            .map(|e| serde_json::to_value(e).map_err(|_| ApiError::internal()))
            .collect::<Result<_, _>>()?;
        events.extend(super::super::recurrence::instances(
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
                    if t["type"] == "all_day" { 0 } else { 1 },
                    t["start_date"]
                        .as_str()
                        .or(t["start_at"].as_str())
                        .unwrap_or("")
                        .to_owned(),
                    v["id"].as_str().unwrap_or("").to_owned(),
                )
            };
            key(a).cmp(&key(b))
        });
    }
    let todos = if categories.deadlines {
        super::super::todos::range(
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
        super::super::todos::plan_range(tx, &from, &until, &search)?
    } else {
        vec![]
    };
    if events.len() + todos.len() + todo_plans.len() > 10_000 {
        return Err(ApiError::bad_request("calendar_query_limit"));
    }
    // Preserve the original default response and ordering, including empty arrays.
    Ok(Reply::ok(
        json!({"events":events,"todos":todos,"todo_plans":todo_plans,
        "start_date":range.start_date,"end_date":range.end_date,"time_zone":range.time_zone}),
    ))
}
