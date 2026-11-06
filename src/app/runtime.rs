use crate::core::{backup, config, identity, storage};

use std::{
    error::Error,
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

pub(crate) async fn entry() -> ExitCode {
    // MCP is a client of an explicitly selected server. Dispatch before tracing,
    // Config::from_env, signals, or any default database initialization.
    let command = match super::cli::parse(std::env::args_os().skip(1).collect()) {
        Ok(command) => command,
        Err(_) if std::env::args_os().nth(1).is_some_and(|arg| arg == "mcp") => {
            eprintln!("MCP configuration rejected; see docs/mcp.md");
            return ExitCode::FAILURE;
        }
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    if let super::cli::Command::McpLogin {
        path,
        username,
        stdin,
    } = command
    {
        return match crate::mcp::login(&path, username, stdin).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(_) => {
                eprintln!(
                    "Login failed; check account/password, service and private state. No pending requests were discarded."
                );
                ExitCode::FAILURE
            }
        };
    }
    if let super::cli::Command::Mcp(path) = command {
        return match crate::mcp::run(&path).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(_) => {
                // Never format library errors, config, credentials, or tool input.
                eprintln!(
                    "MCP stopped; configuration, state or transport unavailable; see docs/mcp.md"
                );
                ExitCode::FAILURE
            }
        };
    }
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
        super::cli::Command::Device(command) => Some(command),
        super::cli::Command::Serve => None,
        super::cli::Command::Mcp(_) | super::cli::Command::McpLogin { .. } => {
            unreachable!("MCP was dispatched before server configuration")
        }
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
