//! Calendar event authority and typed rules; history is never a writable calendar.
mod commands;
mod sync;
pub(crate) use sync::{sync_canonical, sync_command};
pub(crate) mod http;
mod model;
mod queries;
mod rules;
use commands::mutate;
use model::Operation;
pub(crate) use model::{Event, EventData, EventTime, Mutation};
use queries::read;
#[cfg(test)]
mod tests;
