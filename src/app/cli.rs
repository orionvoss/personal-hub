use crate::core::{backup, identity};
use std::ffi::OsString;

pub(super) enum Command {
    Serve,
    Device(identity::Command),
    Backup(backup::Command),
    Mcp(std::path::PathBuf),
    McpLogin {
        path: std::path::PathBuf,
        username: String,
        stdin: bool,
    },
}

pub(super) fn parse(arguments: Vec<OsString>) -> Result<Command, String> {
    if arguments.first().is_some_and(|argument| argument == "mcp") {
        return match arguments.as_slice() {
            [_, action, flag, path, user, username]
                if action == "login" && flag == "--config" && user == "--username" =>
            {
                Ok(Command::McpLogin {
                    path: path.into(),
                    username: username.to_str().ok_or("invalid_username")?.into(),
                    stdin: false,
                })
            }
            [_, action, flag, path, user, username, input]
                if action == "login"
                    && flag == "--config"
                    && user == "--username"
                    && input == "--password-stdin" =>
            {
                Ok(Command::McpLogin {
                    path: path.into(),
                    username: username.to_str().ok_or("invalid_username")?.into(),
                    stdin: true,
                })
            }
            [_, flag, path] if flag == "--config" && !path.is_empty() => {
                Ok(Command::Mcp(path.into()))
            }
            _ => Err("Usage: personal-hub mcp --config /absolute/private/config.json".into()),
        };
    }
    // Explicit backup paths bypass configuration and never open the default database.
    if arguments
        .first()
        .is_some_and(|argument| argument == "backup")
    {
        return backup::Command::parse(arguments).map(Command::Backup);
    }
    Ok(match identity::Command::parse(arguments)? {
        Some(command) => Command::Device(command),
        None => Command::Serve,
    })
}
