//! Shared protocol, legacy writes and delivery of the unified history.
mod changes;
pub(crate) mod conflicts;
pub(crate) mod http;
mod model;
mod protocol;
mod records;
mod snapshots;
pub(crate) use model::{Operation, Push};
pub(crate) use protocol::{PROTOCOL, check_generation, valid_generation};
