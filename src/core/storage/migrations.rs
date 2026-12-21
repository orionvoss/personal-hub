use super::schema::{APPLICATION_ID, SCHEMA_VERSION, validate_schema};
use rusqlite::{Connection, TransactionBehavior};

pub(super) const INITIAL: &str = include_str!("../../../migrations/initial.sql");

pub(crate) fn upgrade(connection: &mut Connection) -> Result<(), String> {
    initialize(connection, INITIAL)
}

pub(super) fn old_schema_error(version: i32) -> String {
    format!(
        "unsupported database version {version}; initialize schema {SCHEMA_VERSION} at a new path"
    )
}

pub(super) fn initialize(connection: &mut Connection, sql: &str) -> Result<(), String> {
    // Check identity while holding the write lock so two first starts cannot race.
    let tx = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| format!("cannot lock database: {e}"))?;
    let (app, version, populated): (i32,i32,bool) = tx.query_row(
        "SELECT application_id,user_version,EXISTS(SELECT 1 FROM sqlite_schema WHERE name NOT GLOB 'sqlite_*')
         FROM pragma_application_id,pragma_user_version", [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)))
        .map_err(|e| format!("cannot inspect database: {e}"))?;
    match (app, version, populated) {
        (0, 0, false) => {
            tx.execute_batch(sql)
                .and_then(|()| tx.pragma_update(None, "application_id", APPLICATION_ID))
                .and_then(|()| tx.pragma_update(None, "user_version", SCHEMA_VERSION))
                .map_err(|e| format!("cannot initialize database: {e}"))?;
        }
        (APPLICATION_ID, SCHEMA_VERSION, _) => (),
        (APPLICATION_ID, v, _) if v != 0 => return Err(old_schema_error(v)),
        _ => return Err("unrecognized database identity/schema".into()),
    }
    validate_schema(&tx, SCHEMA_VERSION)?;
    tx.commit()
        .map_err(|e| format!("cannot commit database initialization: {e}"))
}
