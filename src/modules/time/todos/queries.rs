//! Todo query entry points with shared bounds and deadline ordering.
mod calendar;
mod list;
mod row;

pub(crate) use calendar::{plan_range, range};
pub(super) use list::{list, list_at, read};

use super::model::{Deadline, Todo};
use crate::{core::http::ApiError, modules::time::dates};
use chrono_tz::Tz;

pub(super) const RESULT_LIMIT: usize = 10_000;
fn bounded(todos: Vec<Todo>) -> Result<Vec<Todo>, ApiError> {
    if todos.len() > RESULT_LIMIT {
        return Err(ApiError::bad_request("todo_query_limit"));
    }
    Ok(todos)
}

// Compute once per row, not inside O(n log n) comparisons. UTC strings keep
// nanoseconds; display-zone dates only group results, never change identity.
fn sort(todos: &mut [Todo], tz: Tz) {
    todos.sort_by_cached_key(|todo| {
        let (day, kind, at) = match &todo.deadline {
            Some(Deadline::Date { date }) => (date.clone(), 0, String::new()),
            Some(Deadline::Instant { at, .. }) => (
                dates::instant(at)
                    .expect("validated deadline")
                    .with_timezone(&tz)
                    .date_naive()
                    .to_string(),
                1,
                at.clone(),
            ),
            None => ("9999-99-99".to_owned(), 2, String::new()),
        };
        (day, kind, at, todo.id.clone())
    });
}
