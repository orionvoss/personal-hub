//! Stored series, stable single instances and bounded calendar-window queries.
mod instance;
mod series;
mod window;

pub(super) use instance::{overlaps, read_instance};
pub(super) use series::{exceptions, find, list, read};
pub(in crate::modules::time) use window::instances;

pub(super) const RESULT_LIMIT: usize = 10_000;
