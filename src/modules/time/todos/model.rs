use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Todo {
    pub(crate) id: String,
    pub(crate) version: i64,
    pub(crate) deleted: bool,
    pub(crate) title: Option<String>,
    pub(crate) completed: Option<bool>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Mutation {
    pub(crate) request_id: String,
    pub(crate) todo_id: String,
    pub(crate) base_version: i64,
    pub(crate) operation: Operation,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Operation {
    Create { title: String },
    SetTitle { title: String },
    SetCompleted { completed: bool },
    Delete {},
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Status {
    #[default]
    All,
    Incomplete,
    Completed,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct List {
    #[serde(default)]
    pub(crate) status: Status,
}
