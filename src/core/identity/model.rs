use serde::Serialize;

#[derive(Clone, Serialize)]
pub(crate) struct Device {
    pub(crate) device_id: String,
    pub(crate) acknowledged_cursor: i64,
    pub(crate) sync_generation: String,
    pub(crate) baseline_required: bool,
    #[serde(skip_serializing_if = "super::Scope::is_all")]
    pub(crate) sync_scope: super::Scope,
    #[serde(skip)]
    pub(crate) baseline_target: i64,
    #[serde(skip)]
    pub(crate) baseline_seen_cursor: i64,
}

pub(crate) fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
}
