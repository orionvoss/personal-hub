use super::{
    config::{Config, LoginState},
    state::{Journal, lock_directory, publish},
};
use serde_json::{Value, json};
use std::{fs, io::ErrorKind, os::unix::fs::DirBuilderExt, path::Path};

pub(crate) async fn run(path: &Path, username: String, stdin: bool) -> Result<(), String> {
    let config = Config::load(path)?;
    match fs::DirBuilder::new().mode(0o700).create(&config.state_dir) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
        Err(_) => return Err("state_directory_unavailable".into()),
    }
    let in_use = "stop_mcp_before_login";
    let directory = lock_directory(&config.state_dir, in_use)?;
    let previous = if config.state_dir.join("login.json").exists() {
        Some(config.login_state()?)
    } else {
        None
    };
    let mut journal = if config.state_dir.join("adapter.lock").exists()
        || config.state_dir.join("state.json").exists()
    {
        let binding = previous.as_ref().ok_or("login_required")?.binding();
        Some(Journal::open(
            &config.state_dir,
            binding,
            &directory,
            in_use,
        )?)
    } else {
        None
    };
    let password = crate::core::identity::read_password(stdin)?;
    let mut body = json!({"username":username,"password":password,"program":true});
    if let Some(a) = &previous {
        body["client"] = json!({"id":a.client_id,"secret":a.client_secret});
    }
    let response = config
        .http(None)?
        .post(format!(
            "{}/auth/login",
            config.service_url.trim_end_matches('/')
        ))
        .header("X-Personal-Hub-Login", "1")
        .json(&body)
        .send()
        .await
        .map_err(|_| "login_service_unavailable")?;
    if !response.status().is_success() {
        return Err("login_rejected; verify account/password or retry after rate limit".into());
    }
    let data: Value = response
        .json()
        .await
        .map_err(|_| "invalid_login_response")?;
    let a = LoginState {
        format: 1,
        service_url: config.service_url.clone(),
        client_id: data["client"]["id"]
            .as_str()
            .ok_or("invalid_login_response")?
            .into(),
        client_secret: data["client"]["secret"]
            .as_str()
            .ok_or("invalid_login_response")?
            .into(),
        session_token: data["session_token"]
            .as_str()
            .ok_or("invalid_login_response")?
            .into(),
    };
    a.validate(&config.service_url)
        .map_err(|_| "invalid_login_response")?;
    if previous
        .as_ref()
        .is_some_and(|old| old.client_id != a.client_id || old.client_secret != a.client_secret)
    {
        return Err("login_client_identity_changed".into());
    }
    publish(
        &config.state_dir,
        "login.json",
        &a,
        "login_state_unavailable",
    )?;
    // A new login may clear only access expiry, never a generation/state failure.
    if let Some(journal) = &mut journal
        && journal.state.stopped.as_deref() == Some("unauthorized")
    {
        journal.state.stopped = None;
        journal.save()?;
    }
    eprintln!(
        "Login saved. MCP will use this client's existing progress and original pending operations."
    );
    Ok(())
}
