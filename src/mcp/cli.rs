use std::{ffi::OsString, path::Path, process::ExitCode};

pub(crate) async fn entry(arguments: &[OsString]) -> ExitCode {
    let (result, message) = match arguments {
        [_, flag, path] if flag == "--config" && !path.is_empty() => (
            super::run(Path::new(path)).await,
            "MCP stopped: check the configuration, private state or transport. See docs/mcp.md.",
        ),
        [_, action, flag, path, rest @ ..]
            if action == "login"
                && flag == "--config"
                && !path.is_empty()
                && (rest.is_empty()
                    || matches!(rest, [input] if input == "--access-key-stdin")) =>
        {
            (
                super::login::run(Path::new(path), !rest.is_empty()).await,
                "Login failed: check the access key, service URL, rate limit and private state. Pending requests were retained.",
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
