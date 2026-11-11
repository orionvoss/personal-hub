//! Persistent manual reconciliation. Never chooses a winner or merges fields.
use crate::core::{
    http::{ApiError, Reply},
    identity::{Device, valid_id},
};
use rusqlite::{Connection, OptionalExtension, Row, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

mod candidates;
mod decisions;
mod history;
mod queries;
mod storage;

use candidates::{canonical_command, entity_id, local_candidate};
pub(crate) use decisions::Decision;
pub(super) use decisions::{Apply, apply, decide};
pub(crate) use history::historical;
pub(super) use queries::{List, detail, list};
use storage::parse;
pub(crate) use storage::{Conflict, capture};
