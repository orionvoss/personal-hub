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
pub(crate) const SCHEMA_VERSION: i64 = 26;
pub(crate) const SYNC_PROTOCOL: &str = "16";
#[allow(dead_code)]
pub(crate) const MODULE_SYNC_PROTOCOL: i64 = 3;

#[path = "../../src/core/identity/key.rs"]
mod key;
pub(crate) use key::auth_key;

mod backup;
mod http;
pub(crate) mod mail_provider;
mod mcp;
mod process;
mod replica;
pub(crate) mod ui_browser_seed;

pub(crate) use backup::*;
pub(crate) use http::*;
pub(crate) use mcp::*;
pub(crate) use process::{Fixture, Server};
pub(crate) use replica::*;
