use super::model::{Deadline, Mutation, Operation, Plan, Todo};
use crate::{
    core::identity::valid_id,
    modules::time::{dates, text::valid_title},
};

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
        dates::timed_interval(&mut self.start_at, &mut self.end_at, &self.time_zone).map_err(|e| {
            if e == "invalid_event_interval" {
                "invalid_plan_interval"
            } else {
                e
            }
        })
    }
    pub(crate) fn valid(&self) -> bool {
        let mut copy = self.clone();
        copy.normalize().is_ok() && copy == *self
    }
}
impl Mutation {
    pub(crate) fn organized(&self) -> bool {
        matches!(
            self.operation,
            Operation::CreateOrganized { .. }
                | Operation::SetRelations { .. }
                | Operation::SetOrganizedDetails { .. }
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
    pub(crate) fn normalize(&mut self) -> Result<(), &'static str> {
        if !valid_id(&self.request_id) || !valid_id(&self.todo_id) || self.base_version < 0 {
            return Err("invalid_todo_mutation");
        }
        let title = match &mut self.operation {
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
        Ok(())
    }
    pub(crate) fn valid(&self) -> bool {
        let mut copy = self.clone();
        copy.normalize().is_ok()
            && serde_json::to_string(&copy).ok() == serde_json::to_string(self).ok()
    }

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
        };
        match &self.operation {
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
                todo.deleted = true;
                todo.title = None;
                todo.completed = None;
                todo.deadline = None;
                todo.plan = None;
                todo.relations = None;
            }
        }
        Ok(todo)
    }
}
