use crate::core::{backup, config, identity, storage};

use std::{
    error::Error,
    ffi::OsString,
    future::Future,
    io,
    pin::Pin,
    process::ExitCode,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};

use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::{TcpListener, TcpStream},
    signal::unix::{SignalKind, signal},
    sync::watch,
};
use tracing::{error, info};

pub(crate) async fn entry(arguments: Vec<OsString>) -> ExitCode {
    let command = match super::parse_cli(arguments) {
        Ok(command) => command,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(error) = tracing_subscriber::fmt()
        .with_writer(io::stderr)
        .with_ansi(false)
        .with_target(false)
        .with_max_level(tracing::Level::INFO)
        .try_init()
    {
        eprintln!("ERROR could not initialize logging: {error}");
        return ExitCode::FAILURE;
    }

    info!("starting Personal Hub");

    match run(command).await {
        Ok(()) => {
            info!("Personal Hub stopped");
            ExitCode::SUCCESS
        }
        Err(error) => {
            error!(%error, "Personal Hub exited with an error");
            ExitCode::FAILURE
        }
    }
}

async fn run(selected: super::Command) -> Result<(), Box<dyn Error>> {
    let command = match selected {
        super::Command::Prune(_)
        | super::Command::Storage
        | super::Command::Collect
        | super::Command::Inspect => {
            return super::maintenance::run(selected);
        }
        super::Command::Backup(command) => {
            return backup::run(
                command,
                crate::modules::SYNC_ENTITIES,
                crate::modules::BACKUP_DOMAINS,
            )
            .await
            .map_err(Into::into);
        }
        super::Command::Probe(command) => {
            return crate::modules::probe::run_cli(command)
                .await
                .map_err(Into::into);
        }
        super::Command::Entry(args) => {
            let config = config::Config::from_env()?;
            if !config.db_path.is_file() {
                return Err("entry management requires an initialized database".into());
            }
            let db = storage::Database::open(config.db_path).await?;
            return identity::entry::admin(&db, args, config.bind)
                .await
                .map_err(Into::into);
        }
        super::Command::Owner(command) => Some(command),
        super::Command::Serve => None,
    };
    let config = config::Config::from_env()?;
    if let Some(command) = &command {
        command.preflight(&config.db_path)?;
    }

    // Register SIGINT before announcing readiness, including when a shell launches us.
    let interrupt = signal(SignalKind::interrupt()).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("cannot register Ctrl+C handler: {error}"),
        )
    })?;
    let terminate = signal(SignalKind::terminate()).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("cannot register SIGTERM handler: {error}"),
        )
    })?;

    let database = Arc::new(storage::Database::open(config.db_path.clone()).await?);
    let schema_version: i32 = database
        .call("read schema version", |connection| {
            connection.pragma_query_value(None, "user_version", |row| row.get(0))
        })
        .await?;
    info!(path = %config.db_path.display(), schema_version, "database ready");

    let result = if let Some(command) = command {
        identity::run(&database, command).await.map_err(Into::into)
    } else {
        // Isolate probe database faults so the four business modules always remain available.
        let (probe_db, probe_state, probe_runtime) =
            match crate::modules::probe::storage::ProbeDb::open(config.probe_db_path.clone()).await
            {
                Ok(db) => {
                    let db = Arc::new(db);
                    let state = Arc::new(crate::modules::probe::ProbeState::new(
                        Arc::clone(&db),
                        Arc::clone(&database),
                    ));
                    let rt = match crate::modules::probe::ProbeRuntime::start(Arc::clone(&state))
                        .await
                    {
                        Ok(rt) => {
                            info!(path = %config.probe_db_path.display(), "probe database ready");
                            Some(rt)
                        }
                        Err(_) => {
                            error!(
                                component = "probe",
                                "probe runtime failed to start; continuing in degraded probe mode"
                            );
                            state.mark_db_unavailable("probe_db_unavailable");
                            None
                        }
                    };
                    (Some(db), state, rt)
                }
                Err(_) => {
                    error!(
                        component = "probe",
                        "probe database failed to open; starting Personal Hub in degraded probe mode while preserving the core modules"
                    );
                    let state = Arc::new(crate::modules::probe::ProbeState::degraded(
                        Arc::clone(&database),
                        "probe_db_unavailable",
                    ));
                    (None, state, None)
                }
            };

        let probe_shutdown_state = Arc::clone(&probe_state);
        crate::modules::mail::recover_inflight(Arc::clone(&database)).await?;
        let server = serve(
            config.bind,
            interrupt,
            terminate,
            Arc::clone(&database),
            probe_state,
        );
        let result = tokio::select! {
            result = server => result,
            _ = crate::modules::mail::trash::maintain(Arc::clone(&database)) => unreachable!(),
        };
        if let Some(rt) = probe_runtime {
            rt.shutdown().await;
        }
        probe_shutdown_state.release_db();
        if let Some(db) = probe_db
            && db.close().await.is_err()
        {
            error!(
                component = "probe",
                "failed to close probe database cleanly"
            );
        }
        crate::modules::mail::shutdown(Arc::clone(&database)).await?;
        result
    };
    database.close().await?;
    result
}

async fn serve(
    bind: std::net::SocketAddr,
    mut interrupt: tokio::signal::unix::Signal,
    mut terminate: tokio::signal::unix::Signal,
    database: Arc<storage::Database>,
    probe: Arc<crate::modules::probe::ProbeState>,
) -> Result<(), Box<dyn Error>> {
    let listener = TcpListener::bind(bind).await.map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("cannot bind HTTP listener to {}: {error}", bind),
        )
    })?;

    info!(address = %listener.local_addr()?, "HTTP server listening");

    let (force_close, stopped) = watch::channel(false);
    let probe_shutdown = Arc::clone(&probe);
    let agent = serve_private_agent(
        Arc::clone(&probe),
        stopped.clone(),
        probe.subscribe_shutdown(),
    );
    let listener = DrainListener { listener, stopped };
    let main =
        axum::serve(listener, super::router(database, probe)).with_graceful_shutdown(async move {
            tokio::select! {
                _ = interrupt.recv() => info!("Ctrl+C received; shutting down"),
                _ = terminate.recv() => info!("SIGTERM received; shutting down"),
            }
            // Immediately release any active probe long-poll handlers.
            probe_shutdown.begin_shutdown();
            // Stop accepting now; force only stalled HTTP transport after a
            // grace period. Normal operation has no total request timeout, and
            // a fully drained server does not wait for this task. A cancelled
            // response still requires recovery with the original request ID;
            // admitted database work keeps its transaction/receipt semantics.
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(10)).await;
                let _ = force_close.send(true);
            });
        });
    tokio::try_join!(main, agent)?;
    Ok(())
}

async fn serve_private_agent(
    probe: Arc<crate::modules::probe::ProbeState>,
    stopped: watch::Receiver<bool>,
    mut shutdown: watch::Receiver<bool>,
) -> io::Result<()> {
    let Some(addr) = config::origins().agent_bind else {
        return Ok(());
    };
    // The tunnel address may appear after the main site is ready.
    let mut waiting = false;
    let listener = loop {
        match TcpListener::bind(addr).await {
            Ok(listener) => break listener,
            Err(error) if error.kind() == io::ErrorKind::AddrNotAvailable => {
                if !waiting {
                    tracing::warn!(address = %addr, "waiting for private Agent address; retrying every 5 seconds");
                    waiting = true;
                }
                tokio::select! {
                    _ = shutdown.changed() => return Ok(()),
                    _ = tokio::time::sleep(Duration::from_secs(5)) => {}
                }
            }
            Err(error) => {
                error!(address = %addr, %error, "cannot bind private Agent listener; main site remains available");
                return Ok(());
            }
        }
    };
    info!(address = %addr, "private Agent listener ready");
    let router = crate::modules::probe::http::agent_routes()
        .layer(axum::middleware::from_fn(super::log_server_error))
        .with_state(probe);
    axum::serve(DrainListener { listener, stopped }, router)
        .with_graceful_shutdown(async move {
            let _ = shutdown.changed().await;
        })
        .await
}

// Axum spawns connection tasks internally: dropping/timing out the serve future
// alone does not close them. This listener keeps the ordinary TCP transport and
// adds one bounded watch future per connection, without another socket/FD.
struct DrainListener {
    listener: TcpListener,
    stopped: watch::Receiver<bool>,
}
impl axum::serve::Listener for DrainListener {
    type Io = DrainIo;
    type Addr = std::net::SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        let (stream, address) = axum::serve::Listener::accept(&mut self.listener).await;
        let mut stopped = self.stopped.clone();
        let stop = Box::pin(async move {
            let _ = stopped.wait_for(|value| *value).await;
        });
        (
            DrainIo {
                stream,
                stop,
                stopped: false,
            },
            address,
        )
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        self.listener.local_addr()
    }
}
struct DrainIo {
    stream: TcpStream,
    stop: Pin<Box<dyn Future<Output = ()> + Send>>,
    stopped: bool,
}
impl DrainIo {
    fn check(&mut self, cx: &mut Context<'_>) -> io::Result<()> {
        // Never poll a completed future again, including when Hyper flushes or
        // shuts down a transport after its first read/write error.
        if !self.stopped && self.stop.as_mut().poll(cx).is_ready() {
            self.stopped = true;
        }
        if self.stopped {
            Err(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                "HTTP shutdown grace period elapsed",
            ))
        } else {
            Ok(())
        }
    }
}
impl AsyncRead for DrainIo {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        self.check(cx)?;
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}
impl AsyncWrite for DrainIo {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.check(cx)?;
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }
    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        self.check(cx)?;
        Pin::new(&mut self.stream).poll_write_vectored(cx, bufs)
    }
    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.check(cx)?;
        Pin::new(&mut self.stream).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.check(cx)?;
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::poll_fn;

    #[tokio::test]
    async fn shutdown_transport_wakes_blocked_writer_and_never_repolls_completed_signal() {
        let (force, stopped) = watch::channel(false);
        let mut listener = DrainListener {
            listener: TcpListener::bind("127.0.0.1:0").await.unwrap(),
            stopped,
        };
        let peer = TcpStream::connect(listener.listener.local_addr().unwrap())
            .await
            .unwrap();
        let (mut socket, _) = axum::serve::Listener::accept(&mut listener).await;
        println!(
            "HTTP drain per connection: {} inline bytes beyond TcpStream, {} future allocation bytes; no extra file descriptor",
            std::mem::size_of::<DrainIo>() - std::mem::size_of::<TcpStream>(),
            std::mem::size_of_val(&*socket.stop)
        );
        // The peer never reads. Reuse one small buffer until socket backpressure
        // blocks the writer; do not allocate a large response fixture.
        let mut writer = tokio::spawn(async move {
            let bytes = [0u8; 16 * 1024];
            let result: io::Result<()> = async {
                for _ in 0..2048 {
                    let mut remaining = bytes.as_slice();
                    while !remaining.is_empty() {
                        let written =
                            poll_fn(|cx| Pin::new(&mut socket).poll_write(cx, remaining)).await?;
                        if written == 0 {
                            return Err(io::ErrorKind::WriteZero.into());
                        }
                        remaining = &remaining[written..];
                    }
                }
                Ok(())
            }
            .await;
            (socket, result)
        });
        assert!(
            tokio::time::timeout(Duration::from_millis(50), &mut writer)
                .await
                .is_err()
        );
        force.send(true).unwrap();
        let (mut socket, result) = tokio::time::timeout(Duration::from_secs(2), writer)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::ConnectionAborted);
        for _ in 0..2 {
            let error = poll_fn(|cx| Pin::new(&mut socket).poll_write(cx, b"x"))
                .await
                .unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::ConnectionAborted);
            assert!(
                poll_fn(|cx| Pin::new(&mut socket).poll_flush(cx))
                    .await
                    .is_err()
            );
            let mut byte = [0];
            let mut read = ReadBuf::new(&mut byte);
            assert!(
                poll_fn(|cx| Pin::new(&mut socket).poll_read(cx, &mut read))
                    .await
                    .is_err()
            );
            assert!(
                poll_fn(|cx| Pin::new(&mut socket).poll_shutdown(cx))
                    .await
                    .is_err()
            );
        }
        drop(peer);
    }
}
