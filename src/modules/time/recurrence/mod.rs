//! Repeating series authority, stable ordinal slots and explicit exceptions.
mod commands;
pub(crate) mod http;
mod model;
mod queries;
mod rules;
mod schedule;
pub(crate) use model::{Mutation, Series};
pub(super) use queries::instances;
#[cfg(test)]
mod tests;
