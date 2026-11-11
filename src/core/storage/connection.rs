use rusqlite::{Connection, OpenFlags};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{sync::Semaphore, task::spawn_blocking};

/// One local connection. Admission waits asynchronously; SQL runs on blocking workers.
/// This is a connection boundary, not a domain repository or an HTTP CRUD API.
pub(crate) struct Database {
    connection: Arc<Mutex<Connection>>,
    admission: Arc<Semaphore>,
    path: PathBuf,
}

impl Database {
    pub(crate) async fn open(path: PathBuf) -> Result<Self, String> {
        let worker_path = path.clone();
        let connection = spawn_blocking(move || open_file(&worker_path))
            .await
            .map_err(|_| format!("database {}: open worker failed", path.display()))??;
        Ok(Self {
            connection: Arc::new(Mutex::new(connection)),
            admission: Arc::new(Semaphore::new(1)),
            path,
        })
    }

    pub(crate) async fn call<T, F>(&self, operation: &'static str, action: F) -> Result<T, String>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> rusqlite::Result<T> + Send + 'static,
    {
        let permit = Arc::clone(&self.admission)
            .acquire_owned()
            .await
            .expect("database admission is never closed");
        let connection = Arc::clone(&self.connection);
        let result = spawn_blocking(move || {
            // Keep admission through cancellation and panic. Drop the connection
            // reference before releasing it so close can safely unwrap the Arc.
            let _permit = permit;
            let owned_connection = connection;
            let mut connection = owned_connection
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

    pub(crate) async fn close(self) -> Result<(), String> {
        let permit = self
            .admission
            .acquire_owned()
            .await
            .expect("database admission is never closed");
        let path = self.path;
        let result = spawn_blocking(move || {
            let _permit = permit;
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

pub(super) fn open_file(path: &Path) -> Result<Connection, String> {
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
    super::migrations::upgrade(&mut connection).map_err(context)?;
    Ok(connection)
}

#[cfg(test)]
mod concurrency;
