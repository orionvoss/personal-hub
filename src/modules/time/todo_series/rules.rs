use super::model::*;
use crate::{
    core::identity::valid_id,
    modules::time::{
        dates, repeat_dates,
        text::valid_title,
        todos::{Deadline, Todo, TodoSource},
    },
};
use sha2::{Digest, Sha256};
impl SeriesData {
    pub(crate) fn normalize(&mut self) -> Result<(), &'static str> {
        let anchor = dates::date(&self.start_date)?;
        repeat_dates::normalize(anchor, &mut self.rule)?;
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
        repeat_dates::nominal(
            anchor,
            &self.rule,
            repeat_dates::seek(anchor, &self.rule, day),
        ) == Some(day)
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
