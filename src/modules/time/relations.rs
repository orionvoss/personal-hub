//! Finite project and todo graphs, shared by writes and historical replay.
use super::{projects::Project, todos::Todo};
use crate::core::identity::valid_id;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Relations {
    pub(crate) parent_id: Option<String>,
    pub(crate) primary_project_id: Option<String>,
    pub(crate) project_ids: Vec<String>,
}
impl Relations {
    pub(crate) fn normalize(&mut self) -> Result<(), &'static str> {
        if self.parent_id.as_deref().is_some_and(|v| !valid_id(v))
            || self
                .primary_project_id
                .as_deref()
                .is_some_and(|v| !valid_id(v))
            || self.project_ids.len() > 100
            || self.project_ids.iter().any(|v| !valid_id(v))
        {
            return Err("invalid_todo_relations");
        }
        self.project_ids.sort();
        if self.project_ids.windows(2).any(|v| v[0] == v[1]) {
            return Err("duplicate_project_link");
        }
        Ok(())
    }
    pub(crate) fn valid(&self) -> bool {
        let mut r = self.clone();
        r.normalize().is_ok() && r == *self
    }
    pub(crate) fn references(&self, id: &str) -> bool {
        self.primary_project_id.as_deref() == Some(id) || self.project_ids.iter().any(|p| p == id)
    }
}
#[derive(Default)]
pub(crate) struct Graph {
    pub(crate) projects: BTreeMap<String, Option<String>>,
    pub(crate) todos: BTreeMap<String, Relations>,
}
impl Graph {
    pub(crate) fn load(c: &Connection) -> rusqlite::Result<Self> {
        let mut graph = Self::default();
        for row in c
            .prepare(
                "SELECT id,json_extract(data,'$.parent_id') FROM time_projects WHERE deleted=0",
            )?
            .query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
            })?
        {
            let (id, parent) = row?;
            graph.projects.insert(id, parent);
        }
        for row in c
            .prepare("SELECT id,relations FROM todos WHERE deleted=0")?
            .query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
            })?
        {
            let (id, encoded) = row?;
            graph.todos.insert(
                id,
                encoded
                    .map(|s| serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery))
                    .transpose()?
                    .unwrap_or_default(),
            );
        }
        Ok(graph)
    }
    pub(crate) fn check_project(&self, p: &Project) -> Result<(), &'static str> {
        if p.deleted {
            if self
                .projects
                .values()
                .any(|id| id.as_deref() == Some(&p.id))
            {
                return Err("project_has_children");
            }
            if self.todos.values().any(|r| r.references(&p.id)) {
                return Err("project_has_tasks");
            }
        } else {
            let mut next = p.data.as_ref().and_then(|d| d.parent_id.as_deref());
            let mut seen = BTreeSet::from([p.id.as_str()]);
            while let Some(id) = next {
                if !seen.insert(id) {
                    return Err("project_cycle");
                }
                next = self
                    .projects
                    .get(id)
                    .ok_or("project_parent_not_found")?
                    .as_deref();
            }
        }
        Ok(())
    }
    pub(crate) fn check_todo(&self, t: &Todo) -> Result<(), &'static str> {
        if t.deleted {
            if self
                .todos
                .values()
                .any(|r| r.parent_id.as_deref() == Some(&t.id))
            {
                return Err("todo_has_children");
            }
        } else if let Some(r) = &t.relations {
            for id in r.primary_project_id.iter().chain(r.project_ids.iter()) {
                if !self.projects.contains_key(id) {
                    return Err("project_not_found");
                }
            }
            let mut next = r.parent_id.as_deref();
            let mut seen = BTreeSet::from([t.id.as_str()]);
            while let Some(id) = next {
                if !seen.insert(id) {
                    return Err("todo_cycle");
                }
                next = self
                    .todos
                    .get(id)
                    .ok_or("todo_parent_not_found")?
                    .parent_id
                    .as_deref();
            }
        }
        Ok(())
    }
    pub(crate) fn put_project(&mut self, p: &Project) {
        if p.deleted {
            self.projects.remove(&p.id);
        } else {
            self.projects.insert(
                p.id.clone(),
                p.data.as_ref().and_then(|d| d.parent_id.clone()),
            );
        }
    }
    pub(crate) fn put_todo(&mut self, t: &Todo) {
        if t.deleted {
            self.todos.remove(&t.id);
        } else {
            self.todos
                .insert(t.id.clone(), t.relations.clone().unwrap_or_default());
        }
    }
}
