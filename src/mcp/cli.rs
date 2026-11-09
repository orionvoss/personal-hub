use std::{ffi::OsString, path::Path, process::ExitCode};

pub(crate) async fn entry(arguments: &[OsString]) -> ExitCode {
    let (result, message) = match arguments {
        [_, flag, path] if flag == "--config" && !path.is_empty() => (
            super::run(Path::new(path)).await,
            "MCP stopped: check the configuration, private state or transport. See docs/mcp.md.",
        ),
        [_, action, flag, path, user, username, rest @ ..]
            if action == "login"
                && flag == "--config"
                && user == "--username"
                && (rest.is_empty() || matches!(rest, [input] if input == "--password-stdin")) =>
        {
            let Some(username) = username.to_str() else {
                eprintln!("MCP configuration rejected; see docs/mcp.md");
                return ExitCode::FAILURE;
            };
            (
                super::login::run(Path::new(path), username.into(), !rest.is_empty()).await,
                "Login failed: check the account, service URL and private state. Pending requests were retained.",
            )
        }
        _ => {
            eprintln!("MCP configuration rejected; see docs/mcp.md");
            return ExitCode::FAILURE;
        }
    };
    if result.is_ok() {
        ExitCode::SUCCESS
    } else {
        // Do not render library errors, configuration, credentials or tool input.
        eprintln!("{message}");
        ExitCode::FAILURE
    }
}
