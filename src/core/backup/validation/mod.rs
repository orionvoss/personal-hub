//! Exact schema/history validation plus explicit record/todo/event receipt adapters.
mod database;
mod events;
mod finance;
mod records;
mod recurrence;
mod todos;
pub(super) use database::database;
