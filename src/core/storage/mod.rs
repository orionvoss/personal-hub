//! SQLite workers, atomic embedded migrations and schema inspection.
mod migrations;
mod schema;

pub(crate) use migrations::upgrade;
pub(crate) use schema::{
    APPLICATION_ID, SCHEMA_VERSION, expected_schema, schema_objects, validate_schema,
};

use rusqlite::{Connection, OpenFlags};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
use tokio::{
    sync::{Semaphore, oneshot},
    task::spawn_blocking,
    time::timeout,
};

/// One local connection. Admission waits asynchronously; SQL runs on blocking workers.
/// This is a connection boundary, not a domain repository or an HTTP CRUD API.
pub(crate) struct Database {
    connection: Arc<Mutex<Connection>>,
    admission: Arc<Semaphore>,
    path: PathBuf,
    // Dropped after the other fields when the last database owner goes away.
    release: OnceLock<oneshot::Sender<()>>,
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
            release: OnceLock::new(),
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

    pub(crate) async fn close(self: Arc<Self>) -> Result<(), String> {
        let (release, last_owner) = oneshot::channel();
        self.release
            .set(release)
            .map_err(|_| "database shutdown already started".to_owned())?;
        let connection = Arc::clone(&self.connection);
        let admission = Arc::clone(&self.admission);
        let path = self.path.clone();
        drop(self);

        // Axum can still be dropping router state after HTTP drain. The
        // channel closes when those owners are gone; workers hold admission separately.
        let _ = timeout(Duration::from_secs(5), last_owner)
            .await
            .map_err(|_| "database still in use after shutdown deadline".to_owned())?;
        let permit = admission
            .acquire_owned()
            .await
            .expect("database admission is never closed");
        let result = spawn_blocking(move || {
            let _permit = permit;
            let connection = Arc::try_unwrap(connection)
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
        Ok(_) => reject_previous_generation(path).map_err(context)?,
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
    migrations::upgrade(&mut connection).map_err(context)?;
    Ok(connection)
}

fn reject_previous_generation(path: &Path) -> Result<(), String> {
    use std::io::Read;
    let mut file =
        fs::File::open(path).map_err(|error| format!("cannot inspect SQLite header: {error}"))?;
    let mut header = [0_u8; 100];
    // The SQLite file header contains big-endian user_version and application_id.
    // Identify an old Hub before opening a read/write SQLite connection, which
    // could otherwise recover an old hot journal as a side effect.
    if file.read_exact(&mut header).is_ok() && &header[..16] == b"SQLite format 3\0" {
        let version = i32::from_be_bytes(header[60..64].try_into().unwrap());
        let application = i32::from_be_bytes(header[68..72].try_into().unwrap());
        if application == schema::APPLICATION_ID && (1..24).contains(&version) {
            return Err(migrations::old_schema_error(version));
        }
    }
    Ok(())
}

#[cfg(test)]
mod concurrency {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    };
    use tokio::{task::JoinHandle, time::timeout};

    async fn fixture() -> (tempfile::TempDir, Arc<Database>) {
        let directory = tempfile::tempdir().unwrap();
        let database = Database::open(directory.path().join("concurrency.sqlite3"))
            .await
            .unwrap();
        (directory, Arc::new(database))
    }

    // The sender also releases a blocked worker during test unwinding.
    async fn hold_transaction(
        database: &Arc<Database>,
    ) -> (JoinHandle<Result<(), String>>, mpsc::Sender<()>) {
        let database = Arc::clone(database);
        let (started, ready) = tokio::sync::oneshot::channel();
        let (release, blocked) = mpsc::channel();
        let task = tokio::spawn(async move {
            database
                .call("held transaction", move |connection| {
                    let tx = connection.transaction()?;
                    tx.execute(
                        "INSERT INTO _storage_probe(id,value) VALUES(1,'committed once')",
                        [],
                    )?;
                    started.send(()).unwrap();
                    blocked.recv().map_err(|_| rusqlite::Error::InvalidQuery)?;
                    tx.commit()
                })
                .await
        });
        timeout(Duration::from_secs(2), ready)
            .await
            .unwrap()
            .unwrap();
        (task, release)
    }

    #[test]
    fn queued_cancellation_does_not_allocate_workers_or_execute_sql() {
        let threads = Arc::new(AtomicUsize::new(0));
        let observed = Arc::clone(&threads);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .on_thread_start(move || {
                observed.fetch_add(1, Ordering::SeqCst);
            })
            .build()
            .unwrap();
        runtime.block_on(async {
            let (_directory, database) = fixture().await;
            let (active, release) = hold_transaction(&database).await;
            let initial_threads = threads.load(Ordering::SeqCst);
            let executed = Arc::new(AtomicUsize::new(0));
            let (entered, mut pending) = tokio::sync::mpsc::unbounded_channel();
            let mut waiters = Vec::new();
            for _ in 0..63 {
                let database = Arc::clone(&database);
                let executed = Arc::clone(&executed);
                let entered = entered.clone();
                waiters.push(tokio::spawn(async move {
                    entered.send(()).unwrap();
                    database
                        .call("cancelled queue entry", move |connection| {
                            executed.fetch_add(1, Ordering::SeqCst);
                            connection.execute("DELETE FROM _storage_probe", [])
                        })
                        .await
                }));
            }
            // With a current-thread runtime each sender reaches call's first pending
            // await before this receiver resumes; all 63 calls are now queued.
            for _ in 0..63 {
                pending.recv().await.unwrap();
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
            let occupied_threads = threads.load(Ordering::SeqCst);
            for waiter in &waiters {
                waiter.abort();
            }
            for waiter in waiters {
                assert!(waiter.await.unwrap_err().is_cancelled());
            }
            release.send(()).unwrap();
            active.await.unwrap().unwrap();
            let count = database
                .call("read completed transaction", |connection| {
                    connection.query_row("SELECT count(*) FROM _storage_probe", [], |row| {
                        row.get::<_, i64>(0)
                    })
                })
                .await
                .unwrap();
            assert_eq!(occupied_threads, initial_threads);
            assert_eq!(executed.load(Ordering::SeqCst), 0);
            assert_eq!(count, 1);
            database.close().await.unwrap();
        });
    }

    #[tokio::test]
    async fn cancelled_running_call_keeps_admission_until_commit_and_close_waits() {
        let (directory, database) = fixture().await;
        let (active, release) = hold_transaction(&database).await;
        active.abort();
        assert!(active.await.unwrap_err().is_cancelled());
        assert_eq!(database.admission.available_permits(), 0);
        let router_owner = Arc::clone(&database);
        let mut closing = tokio::spawn(database.close());
        assert!(
            timeout(Duration::from_millis(25), &mut closing)
                .await
                .is_err()
        );
        drop(router_owner);
        assert!(
            timeout(Duration::from_millis(25), &mut closing)
                .await
                .is_err()
        );
        release.send(()).unwrap();
        timeout(Duration::from_secs(2), closing)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let connection = Connection::open_with_flags(
            directory.path().join("concurrency.sqlite3"),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        assert_eq!(
            connection
                .query_row("SELECT count(*) FROM _storage_probe WHERE id=1", [], |r| {
                    r.get::<_, i64>(0)
                })
                .unwrap(),
            1
        );
    }

    #[tokio::test]
    async fn panicking_worker_releases_admission_but_preserves_connection_poisoning() {
        let (_directory, database) = fixture().await;
        let prefix = format!("database {}", database.path.display());
        let error = timeout(
            Duration::from_secs(2),
            database.call("panic probe", |_| -> rusqlite::Result<()> {
                panic!("isolated worker panic");
            }),
        )
        .await
        .unwrap()
        .unwrap_err();
        assert_eq!(error, format!("{prefix}: panic probe worker failed"));
        let error = timeout(
            Duration::from_secs(2),
            database.call("after panic", |_| Ok(())),
        )
        .await
        .unwrap()
        .unwrap_err();
        assert_eq!(
            error,
            format!("{prefix}: cannot after panic: connection lock is poisoned")
        );
        let error = timeout(Duration::from_secs(2), database.close())
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(
            error,
            format!("{prefix}: cannot close: connection lock is poisoned")
        );
    }
}

pub(crate) trait ErrorContext<T> {
    fn context(self, message: &'static str) -> Result<T, String>;
}

impl<T, E> ErrorContext<T> for Result<T, E> {
    fn context(self, message: &'static str) -> Result<T, String> {
        self.map_err(|_| message.to_owned())
    }
}

pub(crate) fn no_violations(connection: &Connection, sql: &str) -> Result<(), String> {
    let count: i64 = connection
        .query_row(sql, [], |row| row.get(0))
        .context("cannot inspect backup business consistency")?;
    if count != 0 {
        return Err("backup business consistency check failed".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
