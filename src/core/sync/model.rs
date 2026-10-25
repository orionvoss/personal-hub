use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Push {
    pub(crate) request_id: String,
    pub(crate) record_id: String,
    pub(crate) base_version: i64,
    pub(crate) operation: Operation,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Operation {
    Put { content: String },
    Delete {},
}

#[derive(Serialize)]
pub(super) struct Record {
    pub(super) id: String,
    pub(super) version: i64,
    pub(super) deleted: bool,
    pub(super) content: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Pull {
    #[serde(default)]
    pub(crate) after: i64,
    #[serde(default = "default_limit")]
    pub(crate) limit: usize,
}

fn default_limit() -> usize {
    100
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Ack {
    pub(crate) cursor: i64,
}
