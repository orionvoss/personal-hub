use super::super::{relations::Relations, repeat_dates::Rule};
use serde::{Deserialize, Serialize};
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
