//! Finite, read-only projections of the existing domain authorities.
use crate::core::{
    http::{ApiError, Reply},
    identity::{self, Credential, valid_id},
    storage::Database,
    sync,
};
use axum::{
    Router,
    extract::{Query, State, rejection::QueryRejection},
    http::HeaderMap,
    routing::get,
};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

mod http;
mod labels;
mod queries;
mod sql;
#[cfg(test)]
mod tests;
pub(crate) use http::routes;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Todo,
    Project,
    Event,
    Finance,
    Mail,
    Material,
}
impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Todo => "todo",
            Self::Project => "project",
            Self::Event => "event",
            Self::Finance => "finance",
            Self::Mail => "mail",
            Self::Material => "material",
        }
    }
}
#[derive(Serialize)]
struct Item {
    kind: Kind,
    id: String,
    title: String,
    detail: String,
    href: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Search {
    #[serde(default)]
    q: String,
    kind: Option<Kind>,
    limit: Option<u16>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reference {
    kind: Kind,
    id: String,
}
