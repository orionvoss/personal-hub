//! A client's immutable replication boundary, not a second business authority.
use crate::core::http::ApiError;
use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ValueRef};
use serde::{Deserialize, Serialize};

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

    pub(crate) fn allows_entity(self, entity: &str) -> bool {
        match self {
            Self::All => matches!(
                entity,
                "record"
                    | "todo"
                    | "event"
                    | "series"
                    | "project"
                    | "todo_series"
                    | "finance"
                    | "material"
                    | "mail"
                    | "vault"
            ),
            Self::Time => matches!(
                entity,
                "todo" | "event" | "series" | "project" | "todo_series"
            ),
            Self::Finance => entity == "finance",
            Self::Material => entity == "material",
            Self::Mail => entity == "mail",
            Self::Vault => entity == "vault",
        }
    }

    pub(crate) fn check_entity(self, entity: &str) -> Result<(), ApiError> {
        if self.is_all() || self.allows_entity(entity) {
            Ok(())
        } else {
            Err(ApiError::conflict("sync_scope_mismatch"))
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
