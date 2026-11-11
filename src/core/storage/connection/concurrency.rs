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
        Arc::try_unwrap(database)
            .ok()
            .unwrap()
            .close()
            .await
            .unwrap();
    });
}

#[tokio::test]
async fn cancelled_running_call_keeps_admission_until_commit_and_close_waits() {
    let (directory, database) = fixture().await;
    let (active, release) = hold_transaction(&database).await;
    active.abort();
    assert!(active.await.unwrap_err().is_cancelled());
    assert_eq!(database.admission.available_permits(), 0);
    let database = Arc::try_unwrap(database).ok().unwrap();
    let mut closing = tokio::spawn(database.close());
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
    let error = timeout(
        Duration::from_secs(2),
        Arc::try_unwrap(database).ok().unwrap().close(),
    )
    .await
    .unwrap()
    .unwrap_err();
    assert_eq!(
        error,
        format!("{prefix}: cannot close: connection lock is poisoned")
    );
}
