//! Apply a command against one version while preserving unrelated todo state.
use super::super::model::{Mutation, Operation, Todo};

impl Mutation {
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
