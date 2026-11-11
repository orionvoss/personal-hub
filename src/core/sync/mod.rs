//! Shared protocol, legacy writes and delivery of the unified history.
mod changes;
pub(crate) mod conflicts;
pub(crate) mod http;
mod model;
mod module_changes;
mod protocol;
mod records;
mod snapshots;
pub(crate) use model::{Operation, Push};
pub(crate) use module_changes::MODULE_PROTOCOL;
pub(crate) use protocol::{PROTOCOL, check_generation, valid_generation};
