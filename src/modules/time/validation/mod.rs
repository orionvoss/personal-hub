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

// Run only on pairs whose stored representation differs. SQL NULL is distinct from JSON null.
fn check_json_pairs(c: &Connection, sql: &str) -> Result<(), String> {
    use crate::core::storage::{ErrorContext, same_json};
    let mut stmt = c.prepare(sql).context("cannot inspect schedule JSON")?;
    let mut rows = stmt.query([]).context("cannot query schedule JSON")?;
    while let Some(row) = rows.next().context("cannot read schedule JSON")? {
        for i in (0..row.as_ref().column_count()).step_by(2) {
            let left: Option<String> = row.get(i).context("invalid schedule JSON")?;
            let right: Option<String> = row.get(i + 1).context("invalid schedule JSON")?;
            match (left, right) {
                (None, None) => (),
                (Some(a), Some(b)) if same_json(&a, &b) => (),
                _ => return Err("schedule snapshot differs from history".into()),
            }
        }
    }
    Ok(())
}
