use crate::core::{backup, identity};
use std::ffi::OsString;

pub(super) enum Command {
    Serve,
    Device(identity::Command),
    Backup(backup::Command),
}

pub(super) fn parse(arguments: Vec<OsString>) -> Result<Command, String> {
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
