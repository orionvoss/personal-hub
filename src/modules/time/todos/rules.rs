//! Todo operation classification, normalization, transition rules, and snapshot validation.
use super::{Deadline, Mutation, Operation, Plan, Todo};
use crate::{
    core::identity::valid_id,
    modules::time::{dates, todo_series::occurrence_id, valid_title},
};

impl Mutation {
    pub(crate) fn recurring(&self) -> bool {
        matches!(
            self.operation,
            Operation::SetSkipped { .. } | Operation::SetRecurringDetails { .. }
        )
    }
    pub(crate) fn scheduled(&self) -> bool {
        matches!(
            self.operation,
            Operation::CreateScheduled { .. }
                | Operation::SetScheduledDetails { .. }
                | Operation::SetRecurringDetails { .. }
        )
    }
    pub(crate) fn organized(&self) -> bool {
        matches!(
            self.operation,
            Operation::CreateOrganized { .. }
                | Operation::SetRelations { .. }
                | Operation::SetOrganizedDetails { .. }
                | Operation::CreateScheduled { .. }
                | Operation::SetScheduledDetails { .. }
                | Operation::SetRecurringDetails { .. }
        )
    }
    pub(crate) fn planning(&self) -> bool {
        matches!(
            self.operation,
            Operation::CreateWithPlan { .. }
                | Operation::SetPlan { .. }
                | Operation::SetPlannedDetails { .. }
        )
    }
    pub(crate) fn legacy(&self) -> bool {
        matches!(
            self.operation,
            Operation::Create { .. }
                | Operation::SetTitle { .. }
                | Operation::SetCompleted { .. }
                | Operation::Delete {}
        )
    }

    // Validate and canonicalize commands without reading or changing stored state.
    pub(crate) fn normalize(&mut self) -> Result<(), &'static str> {
        if !valid_id(&self.request_id) || !valid_id(&self.todo_id) || self.base_version < 0 {
            return Err("invalid_todo_mutation");
        }
        if matches!(
            self.operation,
            Operation::SetRecurringDetails {
                skipped: true,
                completed: true,
                ..
            }
        ) {
            return Err("todo_skipped");
        }
        let title = match &mut self.operation {
            Operation::CreateScheduled {
                title,
                deadline,
                plan,
                extra_plans,
                completed,
                completed_at,
                relations,
            }
            | Operation::SetScheduledDetails {
                title,
                deadline,
                plan,
                extra_plans,
                completed,
                completed_at,
                relations,
            }
            | Operation::SetRecurringDetails {
                title,
                deadline,
                plan,
                extra_plans,
                completed,
                completed_at,
                relations,
                ..
            } => {
                if extra_plans.len() > 31 || (plan.is_none() && !extra_plans.is_empty()) {
                    return Err("invalid_todo_plans");
                }
                if let Some(r) = relations {
                    r.normalize()?;
                }
                if let Some(d) = deadline {
                    d.normalize()?;
                }
                if let Some(p) = plan {
                    p.normalize()?;
                }
                for p in extra_plans {
                    if !matches!(p, Plan::Timed { .. }) {
                        return Err("invalid_todo_plans");
                    }
                    p.normalize()?;
                }
                if let Some(at) = completed_at {
                    if !*completed {
                        return Err("invalid_completion_time");
                    }
                    *at = dates::utc(dates::instant(at)?);
                }
                Some(title)
            }
            Operation::CreateOrganized {
                title,
                deadline,
                plan,
                relations,
            } => {
                if self.base_version != 0 {
                    return Err("invalid_todo_mutation");
                }
                relations.normalize()?;
                if let Some(d) = deadline {
                    d.normalize()?;
                }
                if let Some(p) = plan {
                    p.normalize()?;
                }
                Some(title)
            }
            Operation::SetRelations { relations } => {
                if let Some(r) = relations {
                    r.normalize()?;
                }
                None
            }
            Operation::SetOrganizedDetails {
                title,
                deadline,
                plan,
                relations,
                ..
            } => {
                if let Some(r) = relations {
                    r.normalize()?;
                }
                if let Some(d) = deadline {
                    d.normalize()?;
                }
                if let Some(p) = plan {
                    p.normalize()?;
                }
                Some(title)
            }
            Operation::Create { title } => {
                if self.base_version != 0 {
                    return Err("invalid_todo_mutation");
                }
                Some(title)
            }
            Operation::CreateWithDeadline { title, deadline } => {
                if self.base_version != 0 {
                    return Err("invalid_todo_mutation");
                }
                deadline.normalize()?;
                Some(title)
            }
            Operation::CreateWithPlan {
                title,
                deadline,
                plan,
            } => {
                if self.base_version != 0 {
                    return Err("invalid_todo_mutation");
                }
                plan.normalize()?;
                if let Some(deadline) = deadline {
                    deadline.normalize()?;
                }
                Some(title)
            }
            Operation::SetPlan { plan } => {
                if let Some(plan) = plan {
                    plan.normalize()?;
                }
                None
            }
            Operation::SetPlannedDetails {
                title,
                deadline,
                plan,
                ..
            } => {
                if let Some(plan) = plan {
                    plan.normalize()?;
                }
                if let Some(deadline) = deadline {
                    deadline.normalize()?;
                }
                Some(title)
            }
            Operation::SetTitle { title } => Some(title),
            Operation::SetDetails {
                title, deadline, ..
            } => {
                if let Some(deadline) = deadline {
                    deadline.normalize()?;
                }
                Some(title)
            }
            Operation::SetDeadline { deadline } => {
                if let Some(deadline) = deadline {
                    deadline.normalize()?;
                }
                None
            }
            _ => None,
        };
        if title.is_some_and(|title| !valid_title(title)) {
            return Err("invalid_todo_mutation");
        }
        if matches!(self.operation, Operation::CreateScheduled { .. }) && self.base_version != 0 {
            return Err("invalid_todo_mutation");
        }
        Ok(())
    }
    pub(crate) fn valid(&self) -> bool {
        let mut copy = self.clone();
        copy.normalize().is_ok()
            && serde_json::to_string(&copy).ok() == serde_json::to_string(self).ok()
    }

    // Apply a command against one version while preserving unrelated todo state.
    // All operations share one version and one immutable history.
    pub(crate) fn apply(&self, current: Option<&Todo>) -> Result<Todo, &'static str> {
        if current.is_some_and(|todo| todo.deleted) {
            return Err("todo_deleted");
        }
        let create = matches!(
            self.operation,
            Operation::Create { .. }
                | Operation::CreateWithDeadline { .. }
                | Operation::CreateWithPlan { .. }
                | Operation::CreateOrganized { .. }
                | Operation::CreateScheduled { .. }
        );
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
            Operation::SetSkipped { skipped } => {
                if todo.source.is_none() {
                    return Err("todo_not_recurring");
                }
                if *skipped && todo.completed == Some(true) {
                    return Err("todo_already_completed");
                }
                todo.skipped = *skipped;
            }
            Operation::CreateScheduled {
                title,
                deadline,
                plan,
                extra_plans,
                completed,
                completed_at,
                relations,
            }
            | Operation::SetScheduledDetails {
                title,
                deadline,
                plan,
                extra_plans,
                completed,
                completed_at,
                relations,
            }
            | Operation::SetRecurringDetails {
                title,
                deadline,
                plan,
                extra_plans,
                completed,
                completed_at,
                relations,
                ..
            } => {
                todo.title = Some(title.clone());
                todo.deadline = deadline.clone();
                todo.plan = plan.clone();
                todo.extra_plans = extra_plans.clone();
                todo.completed = Some(*completed);
                todo.completed_at = completed_at.clone();
                todo.relations = relations.clone();
            }
            Operation::CreateOrganized {
                title,
                deadline,
                plan,
                relations,
            } => {
                todo.title = Some(title.clone());
                todo.deadline = deadline.clone();
                todo.plan = plan.clone();
                todo.relations = Some(relations.clone());
            }
            Operation::SetRelations { relations } => todo.relations = relations.clone(),
            Operation::SetOrganizedDetails {
                title,
                deadline,
                plan,
                completed,
                relations,
            } => {
                todo.title = Some(title.clone());
                todo.deadline = deadline.clone();
                todo.plan = plan.clone();
                todo.completed = Some(*completed);
                todo.relations = relations.clone();
            }
            Operation::Create { title } | Operation::SetTitle { title } => {
                todo.title = Some(title.clone())
            }
            Operation::CreateWithDeadline { title, deadline } => {
                todo.title = Some(title.clone());
                todo.deadline = Some(deadline.clone());
            }
            Operation::CreateWithPlan {
                title,
                deadline,
                plan,
            } => {
                todo.title = Some(title.clone());
                todo.deadline = deadline.clone();
                todo.plan = Some(plan.clone());
            }
            Operation::SetPlan { plan } => todo.plan = plan.clone(),
            Operation::SetPlannedDetails {
                title,
                deadline,
                completed,
                plan,
            } => {
                todo.title = Some(title.clone());
                todo.deadline = deadline.clone();
                todo.completed = Some(*completed);
                todo.plan = plan.clone();
            }
            Operation::SetDetails {
                title,
                deadline,
                completed,
            } => {
                todo.completed = Some(*completed);
                todo.title = Some(title.clone());
                todo.deadline = deadline.clone();
            }
            Operation::SetDeadline { deadline } => todo.deadline = deadline.clone(),
            Operation::SetCompleted { completed } => todo.completed = Some(*completed),
            Operation::Delete {} => {
                todo.skipped = false;
                todo.deleted = true;
                todo.title = None;
                todo.completed = None;
                todo.deadline = None;
                todo.plan = None;
                todo.relations = None;
            }
        }
        if let Operation::SetRecurringDetails { skipped, .. } = &self.operation {
            if todo.source.is_none() {
                return Err("todo_not_recurring");
            }
            todo.skipped = *skipped;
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
