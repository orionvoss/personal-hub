//! Date-based recurring tasks; each materialized occurrence is one normal Todo.
pub(crate) mod http;

#[cfg(test)]
pub(crate) use http::LIST_SQL;
pub(crate) use http::{Range, occurrences};

use crate::{
    core::identity::valid_id,
    modules::time::{
        dates::{self, Rule},
        relations::Relations,
        todos::{Deadline, Todo, TodoSource},
        valid_title,
    },
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct SeriesData {
    pub(crate) start_date: String,
    pub(crate) rule: Rule,
    pub(crate) title: String,
    pub(crate) relations: Option<Relations>,
    pub(crate) ended_on: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct TodoSeries {
    pub(crate) id: String,
    pub(crate) version: i64,
    pub(crate) deleted: bool,
    pub(crate) data: Option<SeriesData>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Action {
    Open,
    Complete,
    Skip,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Mutation {
    pub(crate) request_id: String,
    pub(crate) todo_series_id: String,
    pub(crate) base_version: i64,
    pub(crate) operation: Operation,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Operation {
    Create {
        data: SeriesData,
    },
    Replace {
        data: SeriesData,
    },
    End {
        date: String,
    },
    Delete {},
    Materialize {
        date: String,
        action: Action,
        completed_at: Option<String>,
    },
}

pub(crate) fn sync_canonical(
    value: serde_json::Value,
) -> Result<String, crate::core::http::ApiError> {
    let mut request: Mutation = serde_json::from_value(value)
        .map_err(|_| crate::core::http::ApiError::bad_request("invalid_decision_command"))?;
    request
        .normalize()
        .map_err(crate::core::http::ApiError::bad_request)?;
    serde_json::to_string(&request).map_err(|_| crate::core::http::ApiError::internal())
}
pub(crate) fn sync_command(
    tx: &rusqlite::Transaction<'_>,
    device: crate::core::identity::Device,
    value: serde_json::Value,
) -> Result<crate::core::http::Reply, crate::core::http::ApiError> {
    http::mutate(
        tx,
        device,
        serde_json::from_value(value)
            .map_err(|_| crate::core::http::ApiError::bad_request("invalid_decision_command"))?,
    )
}

fn decode_sync_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<serde_json::Value> {
    let encoded: Option<String> = row.get("todo_series_data")?;
    let data = encoded
        .map(|s| serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery))
        .transpose()?;
    Ok(serde_json::json!(TodoSeries {
        id: row.get("todo_series_id")?,
        version: row.get("version")?,
        deleted: row.get("deleted")?,
        data,
    }))
}

fn local_candidate(base: &serde_json::Value, command: &serde_json::Value) -> serde_json::Value {
    let mut local = crate::core::sync::conflicts::base_candidate("todo_series_id", base, command);
    let op = &command["operation"];
    match op["type"].as_str().unwrap_or("") {
        "create" | "replace" => local["data"] = op["data"].clone(),
        "end" => local["data"]["ended_on"] = op["date"].clone(),
        "delete" => {
            local["deleted"] = serde_json::json!(true);
            local["data"] = serde_json::Value::Null;
        }
        _ => return crate::core::sync::conflicts::explicit_candidate(base, op),
    }
    local
}

// A materialization conflicts on the series viewing version, but an existing
// occurrence has its own authority. Preserve that distinction in the review.
fn enrich_conflict_detail(
    c: &rusqlite::Connection,
    conflict: &crate::core::sync::conflicts::Conflict,
    detail: &mut serde_json::Value,
) -> Result<(), crate::core::http::ApiError> {
    let request: Mutation = serde_json::from_value(conflict.command.clone())
        .map_err(|_| crate::core::http::ApiError::internal())?;
    let Operation::Materialize { date, .. } = &request.operation else {
        return Ok(());
    };
    let receipt: String = c.query_row(
        "SELECT response_json FROM todo_series_requests WHERE device_id=?1 AND request_id=?2",
        (&conflict.client_id, &conflict.request_id),
        |r| r.get(0),
    )?;
    let receipt: serde_json::Value =
        serde_json::from_str(&receipt).map_err(|_| crate::core::http::ApiError::internal())?;
    detail["occurrence_remote"] = receipt["todo"].clone();
    detail["occurrence_current"] = crate::core::sync::conflicts::historical_entity(
        c,
        &super::todos::SYNC_ENTITY,
        &occurrence_id(&request.todo_series_id, date),
        None,
    )?;
    // No existing Todo is supplied: this is only the original creation candidate,
    // never a replacement command for the independently materialized occurrence.
    detail["occurrence_local"] = serde_json::json!(
        serde_json::from_value::<TodoSeries>(conflict.base.clone())
            .ok()
            .and_then(|base| request.materialize(Some(&base), None).ok())
            .map(|(todo, _)| todo)
    );
    Ok(())
}

pub(crate) const SYNC_ENTITY: crate::core::sync::EntityAdapter = crate::core::sync::EntityAdapter {
    entity_type: "todo_series",
    scope: crate::core::identity::Scope::Time,
    min_schema: 17,
    sync_id_column: "todo_series_id",
    command_id_field: "todo_series_id",
    request_table: "todo_series_requests",
    sync_columns: &[(17, "todo_series_id"), (17, "todo_series_data")],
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
    enrich_conflict_detail: Some(enrich_conflict_detail),
    receipt_sequence_sql: None,
};

impl SeriesData {
    pub(crate) fn normalize(&mut self) -> Result<(), &'static str> {
        let anchor = dates::date(&self.start_date)?;
        dates::normalize(anchor, &mut self.rule)?;
        if !valid_title(&self.title) {
            return Err("invalid_todo_series_title");
        }
        if let Some(r) = &mut self.relations {
            r.normalize()?;
        }
        if let Some(date) = &self.ended_on {
            dates::date(date)?;
        }
        Ok(())
    }
    pub(crate) fn includes(&self, date: &str) -> bool {
        let Ok(day) = dates::date(date) else {
            return false;
        };
        let Ok(anchor) = dates::date(&self.start_date) else {
            return false;
        };
        if self.ended_on.as_deref().is_some_and(|end| date > end) {
            return false;
        }
        dates::nominal(anchor, &self.rule, dates::seek(anchor, &self.rule, day)) == Some(day)
    }
}
impl TodoSeries {
    pub(crate) fn valid(&self) -> bool {
        if !valid_id(&self.id) || self.version < 1 {
            return false;
        }
        match &self.data {
            None => self.deleted,
            Some(d) => {
                let mut copy = d.clone();
                !self.deleted && copy.normalize().is_ok() && copy == *d
            }
        }
    }
}
impl Mutation {
    pub(crate) fn materialize(
        &self,
        current: Option<&TodoSeries>,
        existing: Option<&Todo>,
    ) -> Result<(Todo, bool), &'static str> {
        if current.is_some_and(|s| s.deleted) {
            return Err("todo_series_deleted");
        }
        let series = current.ok_or("version_conflict")?;
        if series.version != self.base_version {
            return Err("version_conflict");
        }
        let Operation::Materialize {
            date,
            action,
            completed_at,
        } = &self.operation
        else {
            return Err("use_materialize_command");
        };
        if let Some(todo) = existing {
            if !todo
                .source
                .as_ref()
                .is_some_and(|s| s.series_id == series.id && s.nominal_date == *date)
                || todo.id != occurrence_id(&series.id, date)
            {
                return Err("todo_occurrence_identity_taken");
            }
            if todo.deleted {
                return Err("todo_deleted");
            }
            if matches!(action, Action::Open) {
                return Ok((todo.clone(), true));
            }
            return Err("occurrence_already_materialized");
        }
        materialized_todo(series, date, action, completed_at.as_deref()).map(|todo| (todo, false))
    }
    pub(crate) fn normalize(&mut self) -> Result<(), &'static str> {
        if !valid_id(&self.request_id) || !valid_id(&self.todo_series_id) || self.base_version < 0 {
            return Err("invalid_todo_series_mutation");
        }
        match &mut self.operation {
            Operation::Create { data } => {
                if self.base_version != 0 || data.ended_on.is_some() {
                    return Err("invalid_todo_series_mutation");
                }
                data.normalize()?;
            }
            Operation::Replace { data } => data.normalize()?,
            Operation::End { date } => {
                dates::date(date)?;
            }
            Operation::Materialize {
                date,
                action,
                completed_at,
            } => {
                dates::date(date)?;
                match (action, completed_at) {
                    (Action::Complete, Some(at)) => *at = dates::utc(dates::instant(at)?),
                    (Action::Complete, None) | (_, Some(_)) => {
                        return Err("invalid_completion_time");
                    }
                    _ => {}
                }
            }
            Operation::Delete {} => {}
        }
        Ok(())
    }
    pub(crate) fn valid(&self) -> bool {
        let mut c = self.clone();
        c.normalize().is_ok() && serde_json::to_string(&c).ok() == serde_json::to_string(self).ok()
    }
    pub(crate) fn apply(
        &self,
        current: Option<&TodoSeries>,
        has_instances: bool,
    ) -> Result<TodoSeries, &'static str> {
        if current.is_some_and(|s| s.deleted) {
            return Err("todo_series_deleted");
        }
        let create = matches!(self.operation, Operation::Create { .. });
        if current.map_or(0, |s| s.version) != self.base_version || create == current.is_some() {
            return Err("version_conflict");
        }
        let mut next = TodoSeries {
            id: self.todo_series_id.clone(),
            version: self
                .base_version
                .checked_add(1)
                .ok_or("version_exhausted")?,
            deleted: false,
            data: current.and_then(|s| s.data.clone()),
        };
        match &self.operation {
            Operation::Create { data } => next.data = Some(data.clone()),
            Operation::Replace { data } => {
                let old = next.data.as_ref().ok_or("version_conflict")?;
                if data.ended_on != old.ended_on {
                    return Err("use_todo_series_end");
                }
                if (has_instances || old.ended_on.is_some())
                    && (old.start_date != data.start_date || old.rule != data.rule)
                {
                    return Err("todo_series_rule_locked");
                }
                next.data = Some(data.clone());
            }
            Operation::End { date } => {
                let data = next.data.as_mut().ok_or("version_conflict")?;
                if data.ended_on.is_some() {
                    return Err("todo_series_already_ended");
                }
                data.ended_on = Some(date.clone());
            }
            Operation::Delete {} => {
                next.deleted = true;
                next.data = None;
            }
            Operation::Materialize { .. } => return Err("use_materialize_command"),
        }
        Ok(next)
    }
}
pub(crate) fn occurrence_id(series_id: &str, date: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"personal-hub:todo-occurrence:v1\0");
    h.update(series_id.as_bytes());
    h.update([0]);
    h.update(date.as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}
pub(crate) fn materialized_todo(
    series: &TodoSeries,
    date: &str,
    action: &Action,
    completed_at: Option<&str>,
) -> Result<Todo, &'static str> {
    if series.deleted {
        return Err("todo_series_deleted");
    }
    let data = series.data.as_ref().ok_or("todo_series_not_found")?;
    if !data.includes(date) {
        return Err("todo_occurrence_not_found");
    }
    let completed = matches!(action, Action::Complete);
    if completed != completed_at.is_some() {
        return Err("invalid_completion_time");
    }
    let completed_at = completed_at
        .map(|at| dates::instant(at).map(dates::utc))
        .transpose()?;
    Ok(Todo {
        id: occurrence_id(&series.id, date),
        version: 1,
        deleted: false,
        title: Some(data.title.clone()),
        completed: Some(completed),
        deadline: Some(Deadline::Date { date: date.into() }),
        plan: None,
        extra_plans: vec![],
        completed_at,
        relations: data.relations.clone(),
        source: Some(TodoSource {
            series_id: series.id.clone(),
            nominal_date: date.into(),
            series_version: series.version,
        }),
        skipped: matches!(action, Action::Skip),
    })
}
