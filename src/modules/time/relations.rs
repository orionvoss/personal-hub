//! Live relation checks and the graph used to validate historical versions.
use super::{projects::Project, todo_series::TodoSeries, todos::Todo};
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

fn projects_exist(c: &Connection, relations: &Relations) -> rusqlite::Result<bool> {
    if relations.primary_project_id.is_none() && relations.project_ids.is_empty() {
        return Ok(true);
    }
    let mut exists =
        c.prepare_cached("SELECT EXISTS(SELECT 1 FROM time_projects WHERE id=?1 AND deleted=0)")?;
    for id in relations
        .primary_project_id
        .iter()
        .chain(&relations.project_ids)
    {
        if !exists.query_row([id], |row| row.get::<_, bool>(0))? {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(crate) fn live_todo_error(
    c: &Connection,
    todo: &Todo,
) -> rusqlite::Result<Option<&'static str>> {
    if let Some(source) = &todo.source {
        // An old instance still refers to its series after that series is deleted.
        let exists = c
            .prepare_cached("SELECT EXISTS(SELECT 1 FROM todo_series WHERE id=?1)")?
            .query_row([&source.series_id], |row| row.get::<_, bool>(0))?;
        if !exists {
            return Ok(Some("todo_series_not_found"));
        }
    }
    if todo.deleted {
        let (children, series): (bool, bool) = c
            .prepare_cached(
                "SELECT
                    EXISTS(SELECT 1 FROM todos
                       WHERE deleted=0 AND json_extract(relations,'$.parent_id')=?1),
                    EXISTS(SELECT 1 FROM todo_series
                       WHERE deleted=0 AND json_extract(data,'$.relations.parent_id')=?1)",
            )?
            .query_row([&todo.id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        return Ok(if children {
            Some("todo_has_children")
        } else if series {
            Some("todo_has_series")
        } else {
            None
        });
    }
    let Some(relations) = &todo.relations else {
        return Ok(None);
    };
    if !projects_exist(c, relations)? {
        return Ok(Some("project_not_found"));
    }
    let Some(parent) = &relations.parent_id else {
        return Ok(None);
    };
    // The PK gives one possible successor. UNION terminates on an old loop;
    // a valid chain must end at a live node with no parent.
    let (self_link, missing, rooted): (bool, bool, bool) = c
        .prepare_cached(
            "WITH RECURSIVE ancestors(id) AS (
               SELECT ?2
               UNION
               SELECT json_extract(t.relations,'$.parent_id')
               FROM ancestors a JOIN todos t ON t.id=a.id AND t.deleted=0
               WHERE a.id<>?1 AND json_extract(t.relations,'$.parent_id') IS NOT NULL
             )
             SELECT max(a.id=?1), max(t.id IS NULL),
                    max(t.id IS NOT NULL AND json_extract(t.relations,'$.parent_id') IS NULL)
             FROM ancestors a LEFT JOIN todos t ON t.id=a.id AND t.deleted=0",
        )?
        .query_row([&todo.id, parent], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?;
    Ok(if self_link {
        Some("todo_cycle")
    } else if missing {
        Some("todo_parent_not_found")
    } else if !rooted {
        Some("todo_cycle")
    } else {
        None
    })
}

pub(crate) fn live_series_error(
    c: &Connection,
    series: &TodoSeries,
) -> rusqlite::Result<Option<&'static str>> {
    let Some(relations) = series
        .data
        .as_ref()
        .and_then(|data| data.relations.as_ref())
    else {
        return Ok(None);
    };
    if !projects_exist(c, relations)? {
        return Ok(Some("project_not_found"));
    }
    if let Some(parent) = &relations.parent_id {
        let exists = c
            .prepare_cached("SELECT EXISTS(SELECT 1 FROM todos WHERE id=?1 AND deleted=0)")?
            .query_row([parent], |row| row.get::<_, bool>(0))?;
        if !exists {
            return Ok(Some("todo_parent_not_found"));
        }
    }
    Ok(None)
}

pub(crate) fn live_project_error(
    c: &Connection,
    project: &Project,
) -> rusqlite::Result<Option<String>> {
    if project.deleted {
        return c.query_row(
            "SELECT CASE
              WHEN EXISTS(SELECT 1 FROM time_projects WHERE deleted=0 AND json_extract(data,'$.parent_id')=?1)
                THEN 'project_has_children'
              WHEN EXISTS(SELECT 1 FROM todos WHERE deleted=0 AND
                (json_extract(relations,'$.primary_project_id')=?1 OR
                 EXISTS(SELECT 1 FROM json_each(relations,'$.project_ids') WHERE value=?1)))
                THEN 'project_has_tasks'
              WHEN EXISTS(SELECT 1 FROM todo_series WHERE deleted=0 AND
                (json_extract(data,'$.relations.primary_project_id')=?1 OR
                 EXISTS(SELECT 1 FROM json_each(data,'$.relations.project_ids') WHERE value=?1)))
                THEN 'project_has_todo_series'
            END", [&project.id], |r| r.get(0));
    }
    let Some(parent) = project.data.as_ref().and_then(|d| d.parent_id.as_ref()) else {
        return Ok(None);
    };
    // UNION bounds traversal even if the stored chain already contains a cycle.
    c.query_row(
        "WITH RECURSIVE ancestors(id) AS (
           SELECT ?2 UNION
           SELECT json_extract(p.data,'$.parent_id') FROM ancestors a
           JOIN time_projects p ON p.id=a.id AND p.deleted=0
           WHERE a.id<>?1 AND json_extract(p.data,'$.parent_id') IS NOT NULL
         )
         SELECT CASE
           WHEN max(a.id=?1) THEN 'project_cycle'
           WHEN max(p.id IS NULL) THEN 'project_parent_not_found'
           WHEN NOT max(json_extract(p.data,'$.parent_id') IS NULL) THEN 'project_cycle'
         END FROM ancestors a LEFT JOIN time_projects p ON p.id=a.id AND p.deleted=0",
        [&project.id, parent],
        |r| r.get(0),
    )
}

#[derive(Default)]
pub(crate) struct Graph {
    pub(crate) projects: BTreeMap<String, Option<String>>,
    pub(crate) todos: BTreeMap<String, Relations>,
    pub(crate) todo_series: BTreeMap<String, Relations>,
    pub(crate) todo_series_ids: BTreeSet<String>,
}
impl Graph {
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
            if self.todo_series.values().any(|r| r.references(&p.id)) {
                return Err("project_has_todo_series");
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
        if t.source
            .as_ref()
            .is_some_and(|s| !self.todo_series_ids.contains(&s.series_id))
        {
            return Err("todo_series_not_found");
        }
        if t.deleted {
            if self
                .todos
                .values()
                .any(|r| r.parent_id.as_deref() == Some(&t.id))
            {
                return Err("todo_has_children");
            }
            if self
                .todo_series
                .values()
                .any(|r| r.parent_id.as_deref() == Some(&t.id))
            {
                return Err("todo_has_series");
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
    pub(crate) fn check_todo_series(
        &self,
        s: &super::todo_series::TodoSeries,
    ) -> Result<(), &'static str> {
        if s.deleted {
            return Ok(());
        }
        if let Some(r) = s.data.as_ref().and_then(|d| d.relations.as_ref()) {
            if r.primary_project_id
                .iter()
                .chain(&r.project_ids)
                .any(|id| !self.projects.contains_key(id))
            {
                return Err("project_not_found");
            }
            if r.parent_id
                .as_ref()
                .is_some_and(|id| !self.todos.contains_key(id))
            {
                return Err("todo_parent_not_found");
            }
        }
        Ok(())
    }
    pub(crate) fn put_todo_series(&mut self, s: &super::todo_series::TodoSeries) {
        self.todo_series_ids.insert(s.id.clone());
        if s.deleted {
            self.todo_series.remove(&s.id);
        } else {
            self.todo_series.insert(
                s.id.clone(),
                s.data
                    .as_ref()
                    .and_then(|d| d.relations.clone())
                    .unwrap_or_default(),
            );
        }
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
