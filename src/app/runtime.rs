use crate::core::{backup, config, identity, storage};

use std::{error::Error, io, process::ExitCode, sync::Arc};

use tokio::{
    net::TcpListener,
    signal::unix::{SignalKind, signal},
};
use tracing::{error, info};

pub(crate) async fn entry() -> ExitCode {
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

    match run().await {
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

async fn run() -> Result<(), Box<dyn Error>> {
    let command = match super::cli::parse(std::env::args_os().skip(1).collect())? {
        super::cli::Command::Backup(command) => {
            return backup::run(command).await.map_err(Into::into);
        }
        super::cli::Command::Device(command) => Some(command),
        super::cli::Command::Serve => None,
    };
    let config = config::Config::from_env()?;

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
        serve(config.bind, interrupt, Arc::clone(&database)).await
    };
    let database = Arc::try_unwrap(database).map_err(|_| "database still in use after shutdown")?;
    database.close().await?;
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
