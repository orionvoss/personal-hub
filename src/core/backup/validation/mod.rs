//! Exact schema/history validation plus explicit record/todo/event receipt adapters.
mod database;
mod events;
mod records;
mod todos;
pub(super) use database::database;
