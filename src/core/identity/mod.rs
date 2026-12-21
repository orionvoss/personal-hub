//! Independent owner sessions share a receipt namespace within a database generation.
mod auth;
pub(crate) mod entry;
pub(crate) mod http;
mod key;
mod owner;

pub(crate) use auth::{
    BrowserBinding, Credential, authorize_oauth_session, authorized, authorized_read,
};
use auth::{digest, now};
use owner::random_hex;
pub(crate) use owner::{Command, read_auth_key, run};

use crate::core::http::ApiError;
use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ValueRef};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize)]
pub(crate) struct OwnerContext {
    #[serde(skip)]
    csrf: Option<String>,
    pub(crate) receipt_namespace: String,
    pub(crate) sync_generation: String,
    #[serde(skip_serializing_if = "Scope::is_all")]
    pub(crate) access_scope: Scope,
}

pub(crate) fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
}

/// Program session access boundary.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Scope {
    #[default]
    All,
    Time,
    Finance,
    Material,
    Mail,
    Vault,
}

impl Scope {
    pub(crate) const ALL: &[Self] = &[
        Self::All,
        Self::Time,
        Self::Finance,
        Self::Material,
        Self::Mail,
        Self::Vault,
    ];

    pub(crate) fn is_all(&self) -> bool {
        *self == Self::All
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Time => "time",
            Self::Finance => "finance",
            Self::Material => "material",
            Self::Mail => "mail",
            Self::Vault => "vault",
        }
    }

    pub(crate) fn allows(self, required: Self) -> bool {
        self.is_all() || self == required
    }

    pub(crate) fn check(self, required: Self) -> Result<(), ApiError> {
        if self.allows(required) {
            Ok(())
        } else {
            Err(ApiError::conflict("access_scope_mismatch"))
        }
    }
}

impl FromSql for Scope {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        match value.as_str()? {
            "all" => Ok(Self::All),
            "time" => Ok(Self::Time),
            "finance" => Ok(Self::Finance),
            "material" => Ok(Self::Material),
            "mail" => Ok(Self::Mail),
            "vault" => Ok(Self::Vault),
            _ => Err(FromSqlError::InvalidType),
        }
    }
}
