use super::model::{Mutation, Operation, Todo};
use crate::{core::identity::valid_id, modules::time::text::valid_title};

impl Mutation {
    pub(crate) fn valid(&self) -> bool {
        valid_id(&self.request_id)
            && valid_id(&self.todo_id)
            && self.base_version >= 0
            && match &self.operation {
                Operation::Create { title } => self.base_version == 0 && valid_title(title),
                Operation::SetTitle { title } => valid_title(title),
                _ => true,
            }
    }

    // A new key with a matching base version always creates one new version,
    // even if the explicit target state already holds. Same-key retries never do.
    pub(crate) fn apply(&self, current: Option<&Todo>) -> Result<Todo, &'static str> {
        if current.is_some_and(|todo| todo.deleted) {
            return Err("todo_deleted");
        }
        if current.map_or(0, |todo| todo.version) != self.base_version
            || (current.is_none() && !matches!(self.operation, Operation::Create { .. }))
            || (current.is_some() && matches!(self.operation, Operation::Create { .. }))
        {
            return Err("version_conflict");
        }
        let version = self
            .base_version
            .checked_add(1)
            .ok_or("version_exhausted")?;
        let (deleted, title, completed) = match &self.operation {
            Operation::Create { title } => (false, Some(title.clone()), Some(false)),
            Operation::SetTitle { title } => (
                false,
                Some(title.clone()),
                current.and_then(|todo| todo.completed),
            ),
            Operation::SetCompleted { completed } => (
                false,
                current.and_then(|todo| todo.title.clone()),
                Some(*completed),
            ),
            Operation::Delete {} => (true, None, None),
        };
        Ok(Todo {
            id: self.todo_id.clone(),
            version,
            deleted,
            title,
            completed,
        })
    }
}
