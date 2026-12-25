//! Shared single-connection SQLite worker boundary for main and probe databases.

use rusqlite::Connection;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
use tokio::{
    sync::{Semaphore, oneshot},
    task::spawn_blocking,
    time::timeout,
};

pub(crate) struct SqliteWorker {
    connection: Arc<Mutex<Connection>>,
    admission: Arc<Semaphore>,
    path: PathBuf,
    label: &'static str,
    // Dropped after the other fields when the last owner goes away.
    release: OnceLock<oneshot::Sender<()>>,
}

pub(crate) struct PendingClose {
    connection: Arc<Mutex<Connection>>,
    admission: Arc<Semaphore>,
    path: PathBuf,
    label: &'static str,
    last_owner: oneshot::Receiver<()>,
}

impl SqliteWorker {
    pub(crate) fn new(connection: Connection, path: PathBuf, label: &'static str) -> Self {
        Self {
            connection: Arc::new(Mutex::new(connection)),
            admission: Arc::new(Semaphore::new(1)),
            path,
            label,
            release: OnceLock::new(),
        }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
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
            tracing::error!(
                component = "database",
                database = self.label,
                operation,
                "worker failed"
            );
            format!(
                "{} {}: {operation} worker failed",
                self.label,
                self.path.display()
            )
        })?;
        result.map_err(|error| {
            tracing::error!(
                component = "database",
                database = self.label,
                operation,
                "operation failed"
            );
            format!(
                "{} {}: cannot {operation}: {error}",
                self.label,
                self.path.display()
            )
        })
    }

    pub(crate) fn prepare_close(&self) -> Result<PendingClose, String> {
        let (release, last_owner) = oneshot::channel();
        self.release
            .set(release)
            .map_err(|_| format!("{} shutdown already started", self.label))?;
        Ok(PendingClose {
            connection: Arc::clone(&self.connection),
            admission: Arc::clone(&self.admission),
            path: self.path.clone(),
            label: self.label,
            last_owner,
        })
    }

    #[cfg(test)]
    pub(crate) fn available_permits(&self) -> usize {
        self.admission.available_permits()
    }
}

impl PendingClose {
    pub(crate) async fn finish(self, wait_timeout: Duration) -> Result<(), String> {
        // Axum can still be dropping router state after HTTP drain. The
        // channel closes when those owners are gone; workers hold admission separately.
        let _ = timeout(wait_timeout, self.last_owner)
            .await
            .map_err(|_| format!("{} still in use after shutdown deadline", self.label))?;
        let permit = self
            .admission
            .acquire_owned()
            .await
            .expect("database admission is never closed");
        let label = self.label;
        let path = self.path;
        let connection = self.connection;
        let result = spawn_blocking(move || {
            let _permit = permit;
            let connection = Arc::try_unwrap(connection)
                .map_err(|_| "connection is still in use".to_owned())?
                .into_inner()
                .map_err(|_| "connection lock is poisoned".to_owned())?;
            connection.close().map_err(|(_, error)| error.to_string())
        })
        .await
        .map_err(|_| format!("{label} {}: close worker failed", path.display()))?;
        result.map_err(|error| format!("{label} {}: cannot close: {error}", path.display()))
    }
}
