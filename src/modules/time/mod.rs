//! Time owns todo and calendar rules and their authoritative tables.
//! Unified sync history contains immutable snapshots, not another writable model.
mod calendar;
pub(crate) mod dates;
pub(crate) mod events;
pub(crate) mod page;
pub(crate) mod recurrence;
pub(super) mod search;
pub(crate) mod text;
pub(crate) mod todos;
