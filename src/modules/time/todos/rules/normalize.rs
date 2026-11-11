//! Validate and canonicalize commands without reading or changing stored state.
use super::super::model::{Mutation, Operation};
use crate::{
    core::identity::valid_id,
    modules::time::{dates, text::valid_title},
};

impl Mutation {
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
}
