//! Project/period authority; no scheduling or task ownership by containment.
mod commands;
pub(crate) mod http;
mod model;
mod queries;
mod rules;
mod sync;
pub(crate) use model::{Mutation, Project, ProjectData};
pub(crate) use sync::{sync_canonical, sync_command};
