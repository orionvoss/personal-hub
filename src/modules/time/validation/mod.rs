//! Validate schedule tasks, events, recurrence series, projects, and relations.
mod calendar;
mod tasks;

use rusqlite::Connection;

pub(crate) fn validate(connection: &Connection, schema: i32) -> Result<(), String> {
    if schema >= 5 {
        tasks::validate_todos(connection, schema)?;
    }
    if schema >= 6 {
        calendar::validate_events(connection)?;
    }
    if schema >= 7 {
        calendar::validate_recurrence(connection, schema)?;
    }
    if schema >= 15 {
        tasks::validate_projects(connection)?;
    }
    Ok(())
}
