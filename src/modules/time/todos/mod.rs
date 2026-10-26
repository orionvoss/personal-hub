//! Todo authority, rules, transactional writes and HTTP adaptation.
mod commands;
pub(crate) mod http;
mod model;
mod queries;
mod rules;
use commands::mutate;
pub(crate) use model::{Deadline, Mutation, Todo};
use model::{List, Operation};
pub(crate) use queries::range;
#[cfg(test)]
mod tests;
use queries::{list, read};
