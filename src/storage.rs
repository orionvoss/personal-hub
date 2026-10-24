use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use tokio::task::spawn_blocking;
use tracing::info;

// "PHUB": local file-format marker, not an authentication or encryption boundary.
pub const APPLICATION_ID: i32 = 0x5048_5542;
pub const SCHEMA_VERSION: i32 = 6;

#[derive(Clone, Copy)]
struct Migration {
    version: i32,
    name: &'static str,
    sql: &'static str,
}

const MIGRATIONS: [Migration; 6] = [
    Migration {
        version: 1,
        name: "0001_storage_probe",
        sql: include_str!("../migrations/0001_storage_probe.sql"),
    },
    Migration {
        version: 2,
        name: "0002_probe_revision",
        sql: include_str!("../migrations/0002_probe_revision.sql"),
    },
    Migration {
        version: 3,
        name: "0003_device_sync",
        sql: include_str!("../migrations/0003_device_sync.sql"),
    },
    Migration {
        version: 4,
        name: "0004_sync_history",
        sql: include_str!("../migrations/0004_sync_history.sql"),
    },
    Migration {
        version: 5,
        name: "0005_time_todos",
        sql: include_str!("../migrations/0005_time_todos.sql"),
    },
    Migration {
        version: 6,
        name: "0006_calendar_events",
        sql: include_str!("../migrations/0006_calendar_events.sql"),
    },
];

/// One local connection. SQL and mutex waits always run outside Tokio's async workers.
/// This is a connection boundary, not a domain repository or an HTTP CRUD API.
pub struct Database {
    connection: Arc<Mutex<Connection>>,
    path: PathBuf,
}

impl Database {
    pub async fn open(path: PathBuf) -> Result<Self, String> {
        let worker_path = path.clone();
        let connection = spawn_blocking(move || open_file(&worker_path))
            .await
            .map_err(|_| format!("database {}: open worker failed", path.display()))??;
        Ok(Self {
            connection: Arc::new(Mutex::new(connection)),
            path,
        })
    }

    pub async fn call<T, F>(&self, operation: &'static str, action: F) -> Result<T, String>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> rusqlite::Result<T> + Send + 'static,
    {
        let connection = Arc::clone(&self.connection);
        let result = spawn_blocking(move || {
            let mut connection = connection
                .lock()
                .map_err(|_| "connection lock is poisoned".to_owned())?;
            action(&mut connection).map_err(|error| error.to_string())
        })
        .await
        .map_err(|_| {
            format!(
                "database {}: {operation} worker failed",
                self.path.display()
            )
        })?;
        result.map_err(|error| {
            format!(
                "database {}: cannot {operation}: {error}",
                self.path.display()
            )
        })
    }

    pub async fn close(self) -> Result<(), String> {
        let path = self.path;
        let result = spawn_blocking(move || {
            let connection = Arc::try_unwrap(self.connection)
                .map_err(|_| "connection is still in use".to_owned())?
                .into_inner()
                .map_err(|_| "connection lock is poisoned".to_owned())?;
            connection.close().map_err(|(_, error)| error.to_string())
        })
        .await
        .map_err(|_| format!("database {}: close worker failed", path.display()))?;
        result.map_err(|error| format!("database {}: cannot close: {error}", path.display()))
    }
}

fn open_file(path: &Path) -> Result<Connection, String> {
    let context = |error| format!("database {}: {error}", path.display());
    if !path.is_absolute() {
        return Err(context(
            "expected a resolved absolute filesystem path".to_owned(),
        ));
    }
    match fs::metadata(path) {
        Ok(metadata) if !metadata.is_file() => {
            return Err(context("database path is not a regular file".to_owned()));
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(context(format!("cannot inspect database file: {error}"))),
    }
    let parent = path
        .parent()
        .ok_or_else(|| context("missing parent directory".to_owned()))?;
    fs::create_dir_all(parent).map_err(|error| {
        context(format!(
            "cannot create database parent directory {}: {error}",
            parent.display()
        ))
    })?;

    // No URI flag and no in-memory fallback. Existing files are opened without truncation.
    let mut connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| context(format!("cannot open SQLite file: {error}")))?;
    connection
        .busy_timeout(Duration::from_secs(5))
        .map_err(|error| context(format!("cannot configure busy timeout: {error}")))?;
    connection
        .pragma_update(None, "foreign_keys", true)
        .map_err(|error| context(format!("cannot enable foreign keys: {error}")))?;
    connection
        .pragma_update(None, "synchronous", "FULL")
        .map_err(|error| context(format!("cannot configure synchronous writes: {error}")))?;

    let integrity: String = connection
        .query_row("PRAGMA quick_check(1)", [], |row| row.get(0))
        .map_err(|error| context(format!("cannot check SQLite integrity: {error}")))?;
    if integrity != "ok" {
        return Err(context("SQLite integrity check failed".to_owned()));
    }
    migrate(&mut connection, &MIGRATIONS).map_err(context)?;
    Ok(connection)
}

pub fn validate_schema(connection: &Connection, version: i32) -> Result<(), String> {
    if version > 0 {
        let sql = if version == 1 {
            "SELECT id, value FROM _storage_probe LIMIT 0"
        } else {
            "SELECT id, value, revision FROM _storage_probe LIMIT 0"
        };
        connection.prepare(sql).map_err(|error| {
            format!("schema does not match database version {version}: {error}")
        })?;
    }
    if version >= 3 {
        for sql in [
            "SELECT id, token_hash, revoked, acknowledged_cursor FROM devices LIMIT 0",
            "SELECT id, version, deleted, content FROM sync_records LIMIT 0",
            "SELECT sequence, record_id, version, deleted, content, device_id FROM sync_changes LIMIT 0",
            "SELECT device_id, request_id, request_json, response_status, response_json FROM sync_requests LIMIT 0",
        ] {
            connection.prepare(sql).map_err(|error| {
                format!("schema does not match database version {version}: {error}")
            })?;
        }
    }
    if version >= 4 {
        for sql in [
            "SELECT singleton, generation, restored_from_generation, restored_from_backup, restored_at_utc, baseline_sequence FROM sync_history LIMIT 0",
            "SELECT baseline_required, baseline_seen_cursor FROM devices LIMIT 0",
        ] {
            connection.prepare(sql).map_err(|error| {
                format!("schema does not match database version {version}: {error}")
            })?;
        }
        let histories: i64 = connection.query_row(
            "SELECT count(*) FROM sync_history WHERE singleton=1 AND length(generation)=64 AND generation NOT GLOB '*[^0-9a-f]*'",
            [], |row| row.get(0),
        ).map_err(|_| "cannot read sync history")?;
        if histories != 1 {
            return Err("invalid sync history identity".to_owned());
        }
    }
    if version >= 5 {
        for sql in [
            "SELECT id, version, deleted, title, completed FROM todos LIMIT 0",
            "SELECT entity_type, todo_id, title, completed FROM sync_changes LIMIT 0",
            "SELECT device_id, request_id, request_json, response_status, response_json FROM todo_requests LIMIT 0",
        ] {
            connection.prepare(sql).map_err(|error| {
                format!("schema does not match database version {version}: {error}")
            })?;
        }
    }
    if version >= 6 {
        for sql in [
            "SELECT id,version,deleted,data FROM events LIMIT 0",
            "SELECT event_id,event_data FROM sync_changes LIMIT 0",
            "SELECT device_id,request_id,request_json,response_status,response_json FROM event_requests LIMIT 0",
        ] {
            connection.prepare(sql).map_err(|error| {
                format!("schema does not match database version {version}: {error}")
            })?;
        }
    }
    Ok(())
}

/// Build the expected schema in memory, never by migrating a backup original.
pub fn expected_schema(version: i32) -> rusqlite::Result<Vec<(String, String, String, String)>> {
    let connection = Connection::open_in_memory()?;
    for migration in MIGRATIONS
        .iter()
        .filter(|migration| migration.version <= version)
    {
        connection.execute_batch(migration.sql)?;
    }
    schema_objects(&connection)
}

pub fn schema_objects(
    connection: &Connection,
) -> rusqlite::Result<Vec<(String, String, String, String)>> {
    connection.prepare(
        "SELECT type, name, tbl_name, sql FROM sqlite_schema WHERE name NOT GLOB 'sqlite_*' ORDER BY type, name"
    )?.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?.collect()
}

pub fn upgrade(connection: &mut Connection) -> Result<(), String> {
    migrate(connection, &MIGRATIONS)
}

fn migrate(connection: &mut Connection, migrations: &[Migration]) -> Result<(), String> {
    for (index, migration) in migrations.iter().enumerate() {
        if migration.version as usize != index + 1 {
            return Err("invalid embedded migration sequence".to_owned());
        }
    }
    // Lock before reading the version so concurrent startups cannot apply it twice.
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| format!("cannot begin migration transaction: {error}"))?;
    let result = (|| -> Result<(i32, i32), String> {
        let version: i32 = transaction
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(|error| format!("cannot read database version: {error}"))?;
        let latest = migrations.last().map_or(0, |migration| migration.version);
        if version < 0 || version > latest {
            return Err(format!(
                "unsupported database version {version}; supported range is 0..={latest}"
            ));
        }
        let application: i32 = transaction
            .pragma_query_value(None, "application_id", |row| row.get(0))
            .map_err(|error| format!("cannot read database application_id: {error}"))?;
        let objects: i64 = transaction
            .query_row(
                "SELECT count(*) FROM sqlite_schema WHERE name NOT GLOB 'sqlite_*'",
                [],
                |row| row.get(0),
            )
            .map_err(|error| format!("cannot inspect database schema: {error}"))?;
        if (version == 0 && (application != 0 || objects != 0))
            || (version > 0 && application != APPLICATION_ID)
        {
            return Err(format!(
                "unrecognized database identity/schema (application_id={application}, user_version={version})"
            ));
        }
        validate_schema(&transaction, version)?;
        if version < latest {
            transaction
                .pragma_update(None, "application_id", APPLICATION_ID)
                .map_err(|error| format!("cannot record database identity: {error}"))?;
        }
        for migration in migrations
            .iter()
            .filter(|migration| migration.version > version)
        {
            transaction.execute_batch(migration.sql).map_err(|error| {
                format!(
                    "migration {} (version {}) failed: {error}",
                    migration.name, migration.version
                )
            })?;
            transaction
                .pragma_update(None, "user_version", migration.version)
                .map_err(|error| format!("cannot record migration {}: {error}", migration.name))?;
        }
        validate_schema(&transaction, latest)?;
        Ok((version, latest))
    })();

    match result {
        Ok((from, to)) => {
            transaction
                .commit()
                .map_err(|error| format!("cannot commit database migrations: {error}"))?;
            if from != to {
                info!(
                    from_version = from,
                    to_version = to,
                    "database migrations committed"
                );
            }
            Ok(())
        }
        Err(error) => {
            transaction.rollback().map_err(|rollback| {
                format!("{error}; migration rollback also failed: {rollback}")
            })?;
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests;
