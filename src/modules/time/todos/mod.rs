//! Todo authority, rules, transactional writes and HTTP adaptation.
mod commands;
mod sync;
pub(crate) use sync::{sync_canonical, sync_command};
pub(crate) mod http;
mod model;
mod queries;
mod rules;
use commands::mutate;
pub(crate) use commands::store;
pub(crate) use model::{Deadline, Mutation, Plan, Todo, TodoSource};
use model::{List, Operation};
pub(crate) use queries::{plan_range, range};
#[cfg(test)]
mod tests;
use queries::{list, read};
