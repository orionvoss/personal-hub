//! Shared integration-test support. No production fault hooks or alternate server.
pub(crate) use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::Write,
    os::unix::fs::{OpenOptionsExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

pub(crate) use rusqlite::Connection;
pub(crate) use serde_json::{Value, json};
pub(crate) use sha2::{Digest, Sha256};
pub(crate) use tempfile::{NamedTempFile, TempDir};

pub(crate) const BINARY: &str = env!("CARGO_BIN_EXE_personal-hub");
pub(crate) const SCHEMA_VERSION: i64 = 23;
pub(crate) const SYNC_PROTOCOL: &str = "15";
#[allow(dead_code)]
pub(crate) const MODULE_SYNC_PROTOCOL: i64 = 2;
mod backup;
mod history;
mod http;
mod legacy;
pub(crate) mod mail_provider;
mod mcp;
mod module_replica;
mod owner;
mod process;
mod replica;
mod sync;
pub(crate) mod ui_browser_seed;
pub(crate) use backup::*;
pub(crate) use history::*;
pub(crate) use http::*;
pub(crate) use legacy::*;
pub(crate) use mcp::*;
pub(crate) use module_replica::*;
pub(crate) use owner::*;
pub(crate) use process::{Fixture, Server};
pub(crate) use replica::*;
pub(crate) use sync::*;
