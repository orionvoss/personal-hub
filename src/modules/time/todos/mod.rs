//! Todo authority, rules, transactional writes and HTTP adaptation.
mod commands;
pub(crate) mod http;
mod model;
mod queries;
mod rules;
use commands::mutate;
use model::{List, Operation};
pub(crate) use model::{Mutation, Todo};
use queries::{list, read};
