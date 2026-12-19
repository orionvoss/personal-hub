//! One process/HTTP test binary, organized by domain and contract.
#![cfg(target_os = "linux")]
mod support;
use support::*;

#[path = "device_sync/core/mod.rs"]
mod core;
#[path = "device_sync/finance/mod.rs"]
mod finance;
#[path = "device_sync/mail/mod.rs"]
mod mail;
#[path = "device_sync/material.rs"]
mod material;
#[path = "device_sync/mcp/mod.rs"]
mod mcp;
#[path = "device_sync/probe.rs"]
mod probe;
#[path = "device_sync/time/mod.rs"]
mod time;
#[path = "device_sync/vault.rs"]
mod vault;
