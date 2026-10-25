//! SQLite workers, atomic embedded migrations and schema inspection.
mod connection;
mod migrations;
mod schema;
pub(crate) use connection::Database;
pub(crate) use migrations::upgrade;
pub(crate) use schema::{
    APPLICATION_ID, SCHEMA_VERSION, expected_schema, schema_objects, validate_schema,
};
#[cfg(test)]
mod tests;
