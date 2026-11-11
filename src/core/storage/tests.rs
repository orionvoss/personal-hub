//! Storage connection safety and migration regressions, grouped by responsibility.
mod client_scope_migration;
mod connection;
mod finance_migrations;
mod mail_migration;
mod migration_engine;
mod owner_migrations;
mod support;
mod time_migrations;

use super::*;
use super::{
    connection::open_file,
    migrations::{MIGRATIONS, Migration, migrate},
};
use rusqlite::Connection;
use std::{
    fs,
    path::{Path, PathBuf},
};
use support::*;
use tempfile::TempDir;
