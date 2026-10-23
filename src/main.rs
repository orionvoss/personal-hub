mod config;
mod http;
mod storage;

use std::{error::Error, io, process::ExitCode};

use tokio::{
    net::TcpListener,
    signal::unix::{SignalKind, signal},
};
use tracing::{error, info};

#[tokio::main]
async fn main() -> ExitCode {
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
    let config = config::Config::from_env()?;

    // Register SIGINT before announcing readiness, including when a shell launches us.
    let interrupt = signal(SignalKind::interrupt()).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("cannot register Ctrl+C handler: {error}"),
        )
    })?;

    let database = storage::Database::open(config.db_path.clone()).await?;
    let schema_version: i32 = database
        .call("read schema version", |connection| {
            connection.pragma_query_value(None, "user_version", |row| row.get(0))
        })
        .await?;
    info!(path = %config.db_path.display(), schema_version, "database ready");

    let result = serve(config.bind, interrupt).await;
    database.close().await?;
    result
}

async fn serve(
    bind: std::net::SocketAddr,
    mut interrupt: tokio::signal::unix::Signal,
) -> Result<(), Box<dyn Error>> {
    let listener = TcpListener::bind(bind).await.map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("cannot bind HTTP listener to {}: {error}", bind),
        )
    })?;

    info!(address = %listener.local_addr()?, "HTTP server listening");

    axum::serve(listener, http::router())
        .with_graceful_shutdown(async move {
            interrupt.recv().await;
            info!("Ctrl+C received; shutting down");
        })
        .await?;

    Ok(())
}
