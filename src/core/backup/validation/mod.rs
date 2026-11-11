//! Exact schema/history validation plus explicit record/todo/event receipt adapters.
mod access;
mod clients;
mod database;
mod events;
mod finance;
mod mail;
mod material;
mod projects;
mod records;
mod recurrence;
mod todos;
mod vault;
pub(super) use database::database;
