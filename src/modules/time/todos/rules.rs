//! Todo operation normalization, transition rules, and snapshot validation.
use super::{Deadline, Mutation, Operation, Plan, Todo};
use crate::{
    core::identity::valid_id,
    modules::time::{dates, todo_series::occurrence_id, valid_title},
};

impl Mutation {
    // Validate and canonicalize commands without reading or changing stored state.
    pub(crate) fn normalize(&mut self) -> Result<(), &'static str> {
        if !valid_id(&self.request_id) || !valid_id(&self.todo_id) || self.base_version < 0 {
            return Err("invalid_todo_mutation");
        }
        let create = matches!(self.operation, Operation::Create(_));
        let changes = match &mut self.operation {
            Operation::Create(c) | Operation::Update(c) => c,
            Operation::Delete => return Ok(()),
        };
        if (create
            && (self.base_version != 0 || changes.title.is_none() || changes.skipped.is_some()))
            || *changes == super::Changes::default()
            || changes
                .title
                .as_ref()
                .is_some_and(|title| !valid_title(title))
        {
            return Err("invalid_todo_mutation");
        }
        if changes.skipped == Some(true) && changes.completed == Some(true) {
            return Err("todo_skipped");
        }
        if let Some(Some(r)) = &mut changes.relations {
            r.normalize()?;
        }
        if let Some(Some(d)) = &mut changes.deadline {
            d.normalize()?;
        }
        if let Some(Some(p)) = &mut changes.plan {
            p.normalize()?;
        }
        if let Some(extra) = &mut changes.extra_plans {
            if extra.len() > 31
                || (!extra.is_empty()
                    && (changes.plan == Some(None) || (create && changes.plan.is_none())))
            {
                return Err("invalid_todo_plans");
            }
            for p in extra {
                if !matches!(p, Plan::Timed { .. }) {
                    return Err("invalid_todo_plans");
                }
                p.normalize()?;
            }
        }
        if let Some(Some(at)) = &mut changes.completed_at {
            if changes.completed == Some(false) || (create && changes.completed.is_none()) {
                return Err("invalid_completion_time");
            }
            *at = dates::utc(dates::instant(at)?);
        }
        Ok(())
    }
    pub(crate) fn valid(&self) -> bool {
        let mut copy = self.clone();
        copy.normalize().is_ok() && copy == *self
    }

    // Apply a command against one version while preserving unrelated todo state.
    // All operations share one version and one immutable history.
    pub(crate) fn apply(&self, current: Option<&Todo>) -> Result<Todo, &'static str> {
        if current.is_some_and(|todo| todo.deleted) {
            return Err("todo_deleted");
        }
        let create = matches!(self.operation, Operation::Create(_));
        if current.map_or(0, |todo| todo.version) != self.base_version
            || (current.is_none() && !create)
            || (current.is_some() && create)
        {
            return Err("version_conflict");
        }
        let version = self
            .base_version
            .checked_add(1)
            .ok_or("version_exhausted")?;
        let mut todo = Todo {
            id: self.todo_id.clone(),
            version,
            deleted: false,
            title: current.and_then(|t| t.title.clone()),
            completed: Some(current.and_then(|t| t.completed).unwrap_or(false)),
            deadline: current.and_then(|t| t.deadline.clone()),
            plan: current.and_then(|t| t.plan.clone()),
            relations: current.and_then(|t| t.relations.clone()),
            extra_plans: current.map_or_else(Vec::new, |t| t.extra_plans.clone()),
            completed_at: current.and_then(|t| t.completed_at.clone()),
            source: current.and_then(|t| t.source.clone()),
            skipped: current.is_some_and(|t| t.skipped),
        };
        match &self.operation {
            Operation::Create(c) | Operation::Update(c) => {
                if let Some(title) = &c.title {
                    todo.title = Some(title.clone());
                }
                if let Some(deadline) = &c.deadline {
                    todo.deadline = deadline.clone();
                }
                if let Some(plan) = &c.plan {
                    todo.plan = plan.clone();
                }
                if let Some(relations) = &c.relations {
                    todo.relations = relations.clone();
                }
                if let Some(completed) = c.completed {
                    todo.completed = Some(completed);
                }
                if let Some(at) = &c.completed_at {
                    if at.is_some() && todo.completed != Some(true) {
                        return Err("invalid_completion_time");
                    }
                    todo.completed_at = at.clone();
                }
                if let Some(extra) = &c.extra_plans {
                    if !extra.is_empty() && todo.plan.is_none() {
                        return Err("invalid_todo_plans");
                    }
                    todo.extra_plans = extra.clone();
                }
                if let Some(skipped) = c.skipped {
                    if todo.source.is_none() {
                        return Err("todo_not_recurring");
                    }
                    if skipped && c.completed.is_none() && todo.completed == Some(true) {
                        return Err("todo_already_completed");
                    }
                    todo.skipped = skipped;
                }
            }
            Operation::Delete => {
                todo.skipped = false;
                todo.deleted = true;
                todo.title = None;
                todo.completed = None;
                todo.deadline = None;
                todo.plan = None;
                todo.relations = None;
            }
        }
        if todo.plan.is_none() {
            todo.extra_plans.clear();
        }
        if todo.completed != Some(true) {
            todo.completed_at = None;
        }
        if todo.skipped && todo.completed == Some(true) {
            return Err("todo_skipped");
        }
        Ok(todo)
    }
}

// Canonical deadline/plan values and stored todo invariants.
impl Deadline {
    pub(crate) fn normalize(&mut self) -> Result<(), &'static str> {
        match self {
            Self::Date { date } => {
                dates::date(date)?;
            }
            Self::Instant { at, time_zone } => {
                dates::zone(time_zone)?;
                *at = dates::utc(dates::instant(at)?);
            }
        }
        Ok(())
    }
    pub(crate) fn valid(&self) -> bool {
        let mut copy = self.clone();
        copy.normalize().is_ok() && copy == *self
    }
}

impl Plan {
    pub(crate) fn normalize(&mut self) -> Result<(), &'static str> {
        match self {
            Self::AllDay { date } => dates::date(date).map(|_| ()),
            Self::Timed {
                start_at,
                end_at,
                time_zone,
            } => dates::timed_interval(start_at, end_at, time_zone).map_err(|e| {
                if e == "invalid_event_interval" {
                    "invalid_plan_interval"
                } else {
                    e
                }
            }),
        }
    }
    pub(crate) fn valid(&self) -> bool {
        let mut copy = self.clone();
        copy.normalize().is_ok() && copy == *self
    }
}
impl Todo {
    pub(crate) fn valid_recurrence(&self) -> bool {
        if self.skipped
            && (self.deleted
                || self.completed != Some(false)
                || self.completed_at.is_some()
                || self.source.is_none())
        {
            return false;
        }
        self.source.as_ref().is_none_or(|s| {
            valid_id(&s.series_id)
                && s.series_version > 0
                && dates::date(&s.nominal_date).is_ok()
                && self.id == occurrence_id(&s.series_id, &s.nominal_date)
        })
    }
    pub(crate) fn valid_execution(&self) -> bool {
        self.extra_plans.len() <= 31
            && (self.extra_plans.is_empty() || (!self.deleted && self.plan.is_some()))
            && self
                .extra_plans
                .iter()
                .all(|p| matches!(p, Plan::Timed { .. }) && p.valid())
            && self.completed_at.as_ref().is_none_or(|at| {
                !self.deleted
                    && self.completed == Some(true)
                    && dates::instant(at).is_ok_and(|instant| dates::utc(instant) == *at)
            })
    }
}
