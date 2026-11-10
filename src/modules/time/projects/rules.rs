use super::model::{Mutation, Operation, Project, ProjectData};
use crate::{
    core::identity::valid_id,
    modules::time::{dates, text::valid_title},
};
impl ProjectData {
    pub(crate) fn normalize(&mut self) -> Result<(), &'static str> {
        if !valid_title(&self.title)
            || self
                .description
                .as_ref()
                .is_some_and(|s| s.len() > 8192 || s.contains('\0'))
        {
            return Err("invalid_project_text");
        }
        for date in [&self.start_date, &self.end_date].into_iter().flatten() {
            dates::date(date)?;
        }
        if self
            .start_date
            .as_ref()
            .zip(self.end_date.as_ref())
            .is_some_and(|(a, b)| a > b)
        {
            return Err("invalid_project_dates");
        }
        if self.parent_id.as_deref().is_some_and(|id| !valid_id(id)) {
            return Err("invalid_project_parent");
        }
        Ok(())
    }
    pub(crate) fn valid(&self) -> bool {
        let mut v = self.clone();
        v.normalize().is_ok() && v == *self
    }
}
impl Project {
    pub(crate) fn valid(&self) -> bool {
        valid_id(&self.id)
            && self.version > 0
            && if self.deleted {
                self.data.is_none()
            } else {
                self.data.as_ref().is_some_and(ProjectData::valid)
            }
    }
}
impl Mutation {
    pub(crate) fn normalize(&mut self) -> Result<(), &'static str> {
        if !valid_id(&self.request_id) || !valid_id(&self.project_id) || self.base_version < 0 {
            return Err("invalid_project_mutation");
        }
        match &mut self.operation {
            Operation::Create { data } => {
                if self.base_version != 0 {
                    return Err("invalid_project_mutation");
                }
                data.normalize()?;
            }
            Operation::Replace { data } => data.normalize()?,
            Operation::Delete {} => {}
        }
        Ok(())
    }
    pub(crate) fn apply(&self, current: Option<&Project>) -> Result<Project, &'static str> {
        if current.is_some_and(|e| e.deleted) {
            return Err("project_deleted");
        }
        if current.map_or(0, |e| e.version) != self.base_version
            || (current.is_none() && !matches!(self.operation, Operation::Create { .. }))
            || (current.is_some() && matches!(self.operation, Operation::Create { .. }))
        {
            return Err("version_conflict");
        }
        let version = self
            .base_version
            .checked_add(1)
            .ok_or("version_exhausted")?;
        let data = match &self.operation {
            Operation::Create { data } | Operation::Replace { data } => Some(data.clone()),
            Operation::Delete {} => None,
        };
        Ok(Project {
            id: self.project_id.clone(),
            version,
            deleted: data.is_none(),
            data,
        })
    }
}

impl Mutation {
    pub(crate) fn valid(&self) -> bool {
        let mut copy = self.clone();
        copy.normalize().is_ok()
            && serde_json::to_string(&copy).ok() == serde_json::to_string(self).ok()
    }
}
