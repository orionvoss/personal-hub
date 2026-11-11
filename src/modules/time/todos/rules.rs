//! Operation compatibility classification and the todo rule modules.
mod apply;
mod normalize;
mod snapshot;

use super::model::{Mutation, Operation};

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
}
