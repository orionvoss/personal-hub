use super::{
    config::{Config, LoginState},
    state::Journal,
};
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::Path,
};

pub(crate) async fn run(path: &Path, username: String, stdin: bool) -> Result<(), String> {
    let config = Config::load(path)?;
    if !config.state_dir.exists() {
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&config.state_dir)
            .map_err(|_| "state_directory_unavailable")?;
    }
    let m = fs::symlink_metadata(&config.state_dir).map_err(|_| "state_directory_unavailable")?;
    if !m.is_dir() || m.mode() & 0o077 != 0 || m.uid() != rustix::process::geteuid().as_raw() {
        return Err("private_state_directory_required".into());
    }
    let lock_path = config.state_dir.join("adapter.lock");
    let _lock = if lock_path.exists() {
        let f = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
            .open(lock_path)
            .map_err(|_| "state_lock_unavailable")?;
        f.try_lock().map_err(|_| "stop_mcp_before_login")?;
        Some(f)
    } else {
        None
    };
    let previous = if config.state_dir.join("login.json").exists() {
        Some(config.login_state()?)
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
    if previous
        .as_ref()
        .is_some_and(|old| old.client_id != a.client_id || old.client_secret != a.client_secret)
    {
        return Err("login_client_identity_changed".into());
    }
    let mut temp = tempfile::NamedTempFile::new_in(&config.state_dir)
        .map_err(|_| "login_state_unavailable")?;
    temp.as_file()
        .set_permissions(fs::Permissions::from_mode(0o600))
        .map_err(|_| "login_state_unavailable")?;
    serde_json::to_writer(&mut temp, &a).map_err(|_| "login_state_unavailable")?;
    temp.flush()
        .and_then(|()| temp.as_file().sync_all())
        .map_err(|_| "login_state_unavailable")?;
    temp.persist(config.state_dir.join("login.json"))
        .map_err(|_| "login_state_unavailable")?;
    File::open(&config.state_dir)
        .and_then(|f| f.sync_all())
        .map_err(|_| "login_state_unavailable")?;
    // A new login may clear only access expiry, never a generation/state failure.
    drop(_lock);
    if config.state_dir.join("state.json").exists() {
        let (_, binding) = config.client()?;
        let mut journal = Journal::open(&config.state_dir, binding)?;
        if journal.state.stopped.as_deref() == Some("unauthorized") {
            journal.state.stopped = None;
            journal.save()?;
        }
    }
    eprintln!(
        "Login saved. MCP will use this client's existing progress and original pending operations."
    );
    Ok(())
}
