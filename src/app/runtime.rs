use crate::core::{backup, config, identity, storage};

use std::{
    error::Error,
    ffi::OsString,
    io,
    process::ExitCode,
    sync::Arc,
    time::{Duration, Instant},
};

use tokio::{
    net::TcpListener,
    signal::unix::{SignalKind, signal},
};
use tracing::{error, info};

pub(crate) async fn entry(arguments: Vec<OsString>) -> ExitCode {
    let command = match super::cli::parse(arguments) {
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

async fn run(selected: super::cli::Command) -> Result<(), Box<dyn Error>> {
    let command = match selected {
        super::cli::Command::Backup(command) => {
            return backup::run(command).await.map_err(Into::into);
        }
        super::cli::Command::Owner(command) => Some(command),
        super::cli::Command::Serve => None,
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
        crate::modules::mail::recover_inflight(Arc::clone(&database)).await?;
        let result = serve(config.bind, interrupt, Arc::clone(&database)).await;
        crate::modules::mail::shutdown(Arc::clone(&database)).await?;
        result
    };
    close_database(database).await?;
    result
}

async fn serve(
    bind: std::net::SocketAddr,
    mut interrupt: tokio::signal::unix::Signal,
    database: Arc<storage::Database>,
) -> Result<(), Box<dyn Error>> {
    let listener = TcpListener::bind(bind).await.map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("cannot bind HTTP listener to {}: {error}", bind),
        )
    })?;

    info!(address = %listener.local_addr()?, "HTTP server listening");

    axum::serve(listener, super::routes::router(database))
        .with_graceful_shutdown(async move {
            interrupt.recv().await;
            info!("Ctrl+C received; shutting down");
        })
        .await?;

    Ok(())
}

// Axum 0.8 signals its final connection watcher before dropping the connection
// future and router state. Await those final owners after HTTP has drained.
// Never close a shared connection or turn a real leaked owner into success.
async fn close_database(database: Arc<storage::Database>) -> Result<(), String> {
    let database = tokio::task::spawn_blocking(move || {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut owner = database;
        loop {
            match Arc::try_unwrap(owner) {
                Ok(database) => return Ok(database),
                Err(shared) => {
                    owner = shared;
                    if Instant::now() >= deadline {
                        return Err("database still in use after shutdown deadline".to_owned());
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        }
    })
    .await
    .map_err(|_| "database shutdown worker failed".to_owned())??;
    database.close().await
}
