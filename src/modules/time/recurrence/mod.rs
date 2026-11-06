//! Repeating series authority, stable ordinal slots and explicit exceptions.
mod commands;
mod sync;
pub(crate) use sync::{sync_canonical, sync_command};
pub(crate) mod http;
mod model;
mod queries;
mod rules;
mod schedule;
pub(crate) use model::{Mutation, Series};
pub(super) use queries::instances;
#[cfg(test)]
mod tests;
