//! Owner-only backups: private snapshot, strict verification and safe new-path restore.
mod commands;
mod create;
mod error;
mod files;
mod manifest;
mod restore;
mod snapshot;
mod validation;
mod verify;
pub(crate) use commands::{Command, run};
#[cfg(test)]
mod tests;
