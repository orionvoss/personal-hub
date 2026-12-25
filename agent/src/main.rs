//! Lightweight Personal Hub Probe Agent binary (single-threaded Tokio runtime).

mod config;
mod runner;
mod spool;
mod transport;

use config::{AgentFileConfig, StagedConfigFile, read_token_file, validate_server_url};
use probe_core::{AGENT_VERSION, RegisterRequest, RegisterResponse, sysinfo::collect_static_info};
use std::{
    io::{self, Read},
    path::PathBuf,
    process::ExitCode,
    time::Duration,
};
use tokio::{
    signal::unix::{SignalKind, signal},
    sync::watch,
};
use tracing::info;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(err) = tracing_subscriber::fmt()
        .with_writer(io::stderr)
        .with_ansi(false)
        .with_target(false)
        .with_max_level(tracing::Level::INFO)
        .try_init()
    {
        eprintln!("cannot initialize logging: {err}");
        return ExitCode::FAILURE;
    }

    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("cannot start async runtime: {e}");
            return ExitCode::FAILURE;
        }
    };

    match rt.block_on(entry(args)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("personal-hub-agent: {msg}");
            ExitCode::FAILURE
        }
    }
}

async fn entry(args: Vec<String>) -> Result<(), String> {
    let cmd = args.first().map(String::as_str).unwrap_or("help");
    match cmd {
        "version" | "--version" | "-V" => {
            println!("personal-hub-agent {AGENT_VERSION}");
            Ok(())
        }
        "register" => cmd_register(&args[1..]).await,
        "run" => cmd_run(&args[1..]).await,
        "help" | "--help" | "-h" => {
            println!(
                "Usage:\n  personal-hub-agent register --server URL --server-id ID --config PATH (--token-file PATH | --token-stdin)\n  personal-hub-agent run --config PATH [--spool PATH]\n  personal-hub-agent version"
            );
            Ok(())
        }
        other => Err(format!("unknown subcommand: {other}")),
    }
}

async fn cmd_register(args: &[String]) -> Result<(), String> {
    let mut server: Option<String> = None;
    let mut server_id: Option<String> = None;
    let mut config_path: Option<PathBuf> = None;
    let mut spool_path: Option<PathBuf> = None;
    let mut token_file: Option<PathBuf> = None;
    let mut token_stdin = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--server" => {
                i += 1;
                server = Some(args.get(i).ok_or("--server requires a value")?.clone());
            }
            "--server-id" => {
                i += 1;
                server_id = Some(args.get(i).ok_or("--server-id requires a value")?.clone());
            }
            "--config" => {
                i += 1;
                config_path = Some(PathBuf::from(
                    args.get(i).ok_or("--config requires a value")?,
                ));
            }
            "--spool" => {
                i += 1;
                spool_path = Some(PathBuf::from(
                    args.get(i).ok_or("--spool requires a value")?,
                ));
            }
            "--token-file" => {
                i += 1;
                token_file = Some(PathBuf::from(
                    args.get(i).ok_or("--token-file requires a value")?,
                ));
            }
            "--token-stdin" => {
                token_stdin = true;
            }
            other => return Err(format!("unknown register option: {other}")),
        }
        i += 1;
    }

    let server_raw = server.ok_or("--server is required")?;
    let server_url = validate_server_url(&server_raw)?;
    let server_id = server_id.ok_or("--server-id is required")?;
    if !probe_core::valid_probe_id(&server_id) {
        return Err("invalid --server-id".to_owned());
    }
    let config_path = config_path.ok_or("--config is required")?;
    // Preflight config directory writeability BEFORE reading/consuming the one-time token.
    let staged_cfg = StagedConfigFile::prepare(&config_path)?;

    let enrollment_token = match (token_file, token_stdin) {
        (Some(path), false) => read_token_file(&path)?,
        (None, true) => {
            let mut buf = String::new();
            io::stdin()
                .take(1024)
                .read_to_string(&mut buf)
                .map_err(|e| format!("cannot read token from stdin: {e}"))?;
            let t = buf.trim().to_owned();
            if t.is_empty() {
                return Err("enrollment token from stdin is empty".to_owned());
            }
            t
        }
        _ => return Err("specify exactly one of --token-file or --token-stdin".to_owned()),
    };

    let mut cb = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(format!("personal-hub-agent/{AGENT_VERSION}"));
    if config::allow_insecure_loopback() {
        cb = cb.no_proxy();
    }
    let client = cb
        .build()
        .map_err(|e| format!("cannot build HTTP client: {e}"))?;

    let base = server_url.as_str().trim_end_matches('/');
    let endpoint = format!("{base}/probe/agent/register");
    let req = RegisterRequest {
        protocol_version: probe_core::PROBE_PROTOCOL_VERSION,
        server_id: server_id.clone(),
        enrollment_token,
        agent_version: AGENT_VERSION.to_owned(),
        static_info: Some(collect_static_info()),
    };
    let resp = client
        .post(&endpoint)
        .json(&req)
        .send()
        .await
        .map_err(|e| format!("registration request failed: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!(
            "registration rejected with HTTP {}",
            status.as_u16()
        ));
    }
    let parsed: RegisterResponse = resp
        .json()
        .await
        .map_err(|e| format!("invalid registration response: {e}"))?;
    if parsed.protocol_version != probe_core::PROBE_PROTOCOL_VERSION
        || parsed.server_id != server_id
        || !parsed
            .device_token
            .starts_with(&format!("phubp.{server_id}."))
    {
        return Err("server returned invalid agent identity".to_owned());
    }

    let file_cfg = AgentFileConfig {
        server_url: base.to_owned(),
        server_id: parsed.server_id,
        device_token: parsed.device_token,
        spool_path,
    };
    staged_cfg.commit(&file_cfg).map_err(|e| {
        format!(
            "{e}; NOTE: the one-time enrollment token was already consumed on the server — fix disk/permissions and regenerate a new token in 探针 → 服务器详情 → 接入凭据"
        )
    })?;
    info!(
        config = %config_path.display(),
        server_id = %file_cfg.server_id,
        "agent registered successfully (device credential stored with 0600 permissions)"
    );
    Ok(())
}

async fn cmd_run(args: &[String]) -> Result<(), String> {
    let mut config_path: Option<PathBuf> = None;
    let mut spool_override: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--config" => {
                i += 1;
                config_path = Some(PathBuf::from(
                    args.get(i).ok_or("--config requires a value")?,
                ));
            }
            "--spool" => {
                i += 1;
                spool_override = Some(PathBuf::from(
                    args.get(i).ok_or("--spool requires a value")?,
                ));
            }
            other => return Err(format!("unknown run option: {other}")),
        }
        i += 1;
    }

    let config_path = config_path.ok_or("--config is required")?;
    let cfg = AgentFileConfig::load(&config_path)?;
    let spool_path = cfg.resolved_spool_path(&config_path, spool_override.as_deref());

    let mut sigint = signal(SignalKind::interrupt())
        .map_err(|e| format!("cannot register SIGINT handler: {e}"))?;
    let mut sigterm = signal(SignalKind::terminate())
        .map_err(|e| format!("cannot register SIGTERM handler: {e}"))?;
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    tokio::spawn(async move {
        tokio::select! {
            _ = sigint.recv() => {}
            _ = sigterm.recv() => {}
        }
        let _ = shutdown_tx.send(true);
    });

    runner::run_agent(cfg, spool_path, shutdown_rx).await
}
