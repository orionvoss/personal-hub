use super::super::relations::Relations;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Todo {
    pub(crate) id: String,
    pub(crate) version: i64,
    pub(crate) deleted: bool,
    pub(crate) title: Option<String>,
    pub(crate) completed: Option<bool>,
    // Preserve the exact pre-deadline snapshot shape when absent. Receipts are
    // replayed from their stored response, never reconstructed from authority.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) deadline: Option<Deadline>,
    // Absence preserves all schema 5-8 snapshot and receipt shapes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) plan: Option<Plan>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) relations: Option<Relations>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) extra_plans: Vec<Plan>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) completed_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) source: Option<TodoSource>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) skipped: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct TodoSource {
    pub(crate) series_id: String,
    pub(crate) nominal_date: String,
    pub(crate) series_version: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan {
    pub(crate) start_at: String,
    pub(crate) end_at: String,
    pub(crate) time_zone: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Deadline {
    Date { date: String },
    Instant { at: String, time_zone: String },
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Mutation {
    pub(crate) request_id: String,
    pub(crate) todo_id: String,
    pub(crate) base_version: i64,
    pub(crate) operation: Operation,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Operation {
    SetSkipped {
        skipped: bool,
    },
    SetRecurringDetails {
        title: String,
        deadline: Option<Deadline>,
        plan: Option<Plan>,
        extra_plans: Vec<Plan>,
        completed: bool,
        completed_at: Option<String>,
        relations: Option<Relations>,
        skipped: bool,
    },
    CreateScheduled {
        title: String,
        deadline: Option<Deadline>,
        plan: Option<Plan>,
        extra_plans: Vec<Plan>,
        completed: bool,
        completed_at: Option<String>,
        relations: Option<Relations>,
    },
    SetScheduledDetails {
        title: String,
        deadline: Option<Deadline>,
        plan: Option<Plan>,
        extra_plans: Vec<Plan>,
        completed: bool,
        completed_at: Option<String>,
        relations: Option<Relations>,
    },
    CreateOrganized {
        title: String,
        deadline: Option<Deadline>,
        plan: Option<Plan>,
        relations: Relations,
    },
    SetRelations {
        relations: Option<Relations>,
    },
    SetOrganizedDetails {
        title: String,
        deadline: Option<Deadline>,
        completed: bool,
        plan: Option<Plan>,
        relations: Option<Relations>,
    },
    // Legacy tags and field order must not change.
    Create {
        title: String,
    },
    SetTitle {
        title: String,
    },
    SetCompleted {
        completed: bool,
    },
    Delete {},
    CreateWithDeadline {
        title: String,
        deadline: Deadline,
    },
    SetDeadline {
        deadline: Option<Deadline>,
    },
    SetDetails {
        title: String,
        deadline: Option<Deadline>,
        completed: bool,
    },
    CreateWithPlan {
        title: String,
        deadline: Option<Deadline>,
        plan: Plan,
    },
    SetPlan {
        plan: Option<Plan>,
    },
    SetPlannedDetails {
        title: String,
        deadline: Option<Deadline>,
        completed: bool,
        plan: Option<Plan>,
    },
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Status {
    #[default]
    All,
    Incomplete,
    Completed,
    Skipped,
}
impl Status {
    pub(super) fn completed(&self) -> Option<bool> {
        match self {
            Self::All => None,
            Self::Incomplete => Some(false),
            Self::Completed => Some(true),
            Self::Skipped => Some(false),
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct List {
    #[serde(default)]
    pub(crate) status: Status,
    pub(crate) due: Option<Due>,
    pub(crate) plan: Option<PlanFilter>,
    pub(crate) time_zone: Option<String>,
    pub(crate) project_id: Option<String>,
    pub(crate) parent_id: Option<String>,
    #[serde(default)]
    pub(crate) include_recurring: bool,
    pub(crate) start_date: Option<String>,
    pub(crate) end_date: Option<String>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Due {
    All,
    Today,
    Overdue,
    Future,
    None,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PlanFilter {
    All,
    Today,
    None,
}
