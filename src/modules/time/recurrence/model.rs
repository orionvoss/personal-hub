use crate::modules::time::events::EventData;
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Frequency {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Ending {
    Never {},
    Count { count: u32 },
    Until { date: String },
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Rule {
    pub(crate) frequency: Frequency,
    pub(crate) interval: u32,
    // ISO weekdays, Monday=1. Empty except for weekly rules. Sorted, no duplicates.
    pub(crate) weekdays: Vec<u32>,
    pub(crate) ending: Ending,
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Exception {
    pub(crate) position: u32,
    pub(crate) cancelled: bool,
    pub(crate) data: Option<EventData>,
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct SeriesData {
    pub(crate) event: EventData,
    pub(crate) rule: Rule,
    pub(crate) exceptions: Vec<Exception>,
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Series {
    pub(crate) id: String,
    pub(crate) version: i64,
    pub(crate) deleted: bool,
    pub(crate) data: Option<SeriesData>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Mutation {
    pub(crate) request_id: String,
    pub(crate) series_id: String,
    pub(crate) base_version: i64,
    pub(crate) operation: Operation,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Operation {
    Create { event: EventData, rule: Rule },
    Replace { event: EventData, rule: Rule },
    Delete {},
    ReplaceInstance { position: u32, data: EventData },
    CancelInstance { position: u32 },
    RestoreInstance { position: u32 },
}
#[derive(Serialize)]
pub(super) struct Instance {
    pub(super) id: String,
    pub(super) version: i64,
    pub(super) deleted: bool,
    pub(super) data: EventData,
    pub(super) series_id: String,
    pub(super) position: u32,
    pub(super) nominal_date: String,
    pub(super) exception: bool,
    pub(super) rule: Rule,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct List {
    pub(super) after: Option<String>,
    pub(super) limit: Option<u16>,
    pub(super) q: Option<String>,
}
