//! Validate schedule tasks, events, recurrence series, projects, and relations.
mod calendar;
mod tasks;

use rusqlite::Connection;

pub(crate) fn validate(connection: &Connection) -> Result<(), String> {
    tasks::validate_todos(connection)?;
    calendar::validate_events(connection)?;
    calendar::validate_recurrence(connection)?;
    tasks::validate_projects(connection)
}
