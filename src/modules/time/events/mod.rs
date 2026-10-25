//! Calendar event authority and typed rules; history is never a writable calendar.
mod commands;
pub(crate) mod http;
mod model;
mod queries;
mod rules;
use commands::mutate;
pub(crate) use model::{Event, EventData, EventTime, Mutation};
use model::{Operation, Range};
use queries::{list, read};
#[cfg(test)]
mod tests;
