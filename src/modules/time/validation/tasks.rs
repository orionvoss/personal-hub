//! Validate todo, project, and todo-series history, relations, and receipts.
use super::super::{
    projects::{Mutation as ProjectMutation, Project, ProjectData},
    relations::Graph,
    todo_series::{
        Mutation as SeriesMutation, Operation as SeriesOperation, SeriesData, TodoSeries,
        occurrence_id,
    },
    todos::{Mutation as TodoMutation, Todo},
    valid_title,
};
use crate::core::{
    identity::valid_id,
    storage::{ErrorContext as Context, no_violations},
};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) fn validate_todos(connection: &Connection) -> Result<(), String> {
    for sql in [
        "SELECT count(*) FROM todos t LEFT JOIN object_changes c ON c.todo_id=t.id AND c.version=t.version
         WHERE c.sequence IS NULL OR c.deleted IS NOT t.deleted OR c.title IS NOT t.title OR c.completed IS NOT t.completed
         OR t.version!=(SELECT max(version) FROM object_changes WHERE todo_id=t.id)",
        "SELECT count(*) FROM (SELECT todo_id FROM object_changes WHERE entity_type='todo' GROUP BY todo_id
         HAVING min(version)!=1 OR max(version)!=count(*))",
        "SELECT count(*) FROM object_changes c JOIN todos t ON t.id=c.todo_id
         WHERE c.deleted=1 AND (c.version=1 OR c.version!=t.version)",
        "SELECT count(*) FROM object_changes c WHERE c.entity_type='todo' AND c.version>1 AND c.sequence<=
         (SELECT p.sequence FROM object_changes p WHERE p.todo_id=c.todo_id AND p.version=c.version-1)",
    ] {
        no_violations(connection, sql)?;
    }
    no_violations(
        connection,
        "SELECT count(*) FROM object_changes WHERE entity_type='todo' AND version=1 AND deleted!=0",
    )?;
    no_violations(
        connection,
        "SELECT count(*) FROM todos t JOIN object_changes c ON c.todo_id=t.id AND c.version=t.version
         WHERE c.deadline IS NOT t.deadline OR c.plan IS NOT t.plan OR c.relations IS NOT t.relations
            OR c.todo_extra_plans IS NOT t.extra_plans OR c.todo_completed_at IS NOT t.completed_at
            OR c.todo_source IS NOT t.source OR c.todo_skipped IS NOT t.skipped",
    )?;
    no_violations(
        connection,
        "SELECT count(*) FROM object_changes c JOIN object_changes p ON p.todo_id=c.todo_id AND p.version=c.version-1
         WHERE c.entity_type='todo' AND c.todo_source IS NOT p.todo_source",
    )?;
    // Rust Unicode whitespace validation is deliberately the same as the HTTP rule.
    // SQLite trim() alone does not recognize all Unicode whitespace characters.
    let mut statement = connection
        .prepare(
            "SELECT todo_id,version,deleted,title,completed,deadline,plan,relations,
                todo_extra_plans,todo_completed_at,todo_source,todo_skipped
         FROM object_changes WHERE entity_type='todo'",
        )
        .context("cannot inspect todo history")?;
    let todos = statement
        .query_map([], |row| {
            Ok((
                Todo::from_row(row)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, Option<String>>(8)?,
                row.get::<_, Option<String>>(10)?,
                row.get::<_, Option<bool>>(11)?,
            ))
        })
        .context("cannot read todo history")?;
    for todo in todos {
        let (
            todo,
            encoded,
            encoded_plan,
            encoded_relations,
            encoded_extra_plans,
            encoded_source,
            encoded_skipped,
        ) = todo.context("invalid todo snapshot")?;
        if todo.deadline.as_ref().is_some_and(|d| !d.valid())
            || todo
                .deadline
                .as_ref()
                .map(serde_json::to_string)
                .transpose()
                .context("invalid deadline encoding")?
                != encoded
        {
            return Err("invalid canonical todo deadline".to_owned());
        }
        if todo.plan.as_ref().is_some_and(|p| !p.valid())
            || todo
                .plan
                .as_ref()
                .map(serde_json::to_string)
                .transpose()
                .context("invalid plan encoding")?
                != encoded_plan
        {
            return Err("invalid canonical todo plan".to_owned());
        }
        if todo.relations.as_ref().is_some_and(|r| !r.valid())
            || todo
                .relations
                .as_ref()
                .map(serde_json::to_string)
                .transpose()
                .context("invalid relations encoding")?
                != encoded_relations
        {
            return Err("invalid canonical todo relations".into());
        }
        let canonical_extra_plans = if todo.extra_plans.is_empty() {
            None
        } else {
            Some(serde_json::to_string(&todo.extra_plans).context("invalid extra plans encoding")?)
        };
        if !todo.valid_execution() || canonical_extra_plans != encoded_extra_plans {
            return Err("invalid canonical todo execution".into());
        }
        if !todo.valid_recurrence()
            || todo
                .source
                .as_ref()
                .map(serde_json::to_string)
                .transpose()
                .context("invalid todo source encoding")?
                != encoded_source
            || encoded_skipped != todo.skipped.then_some(true)
        {
            return Err("invalid canonical todo recurrence".into());
        }
        if !valid_id(&todo.id)
            || todo.version < 1
            || if todo.deleted {
                todo.title.is_some()
                    || todo.completed.is_some()
                    || todo.deadline.is_some()
                    || todo.plan.is_some()
                    || todo.relations.is_some()
                    || !todo.extra_plans.is_empty()
                    || todo.completed_at.is_some()
                    || todo.skipped
            } else {
                !todo.title.as_deref().is_some_and(valid_title) || todo.completed.is_none()
            }
        {
            return Err("invalid todo history fields".to_owned());
        }
    }
    // No current row may exist without a history. The checks above also require
    // every history to have one atomic receipt (combined in validation::database).
    let orphan: Option<i64> = connection.query_row(
        "SELECT 1 FROM todos WHERE id NOT IN (SELECT todo_id FROM object_changes WHERE entity_type='todo') LIMIT 1",
        [], |row| row.get(0),
    ).optional().context("cannot inspect orphan todos")?;
    if orphan.is_some() {
        return Err("todo has no change history".to_owned());
    }
    Ok(())
}

struct Change {
    sequence: i64,
    kind: String,
    id: String,
    device: String,
    snapshot: Value,
}

#[derive(Default)]
struct State {
    graph: Graph,
    projects: BTreeMap<String, Project>,
    todos: BTreeMap<String, Todo>,
    todo_series: BTreeMap<String, TodoSeries>,
}

impl State {
    fn advance(&mut self, c: &Change) -> Result<(), String> {
        if c.kind == "project" {
            let p: Project =
                serde_json::from_value(c.snapshot.clone()).context("invalid project history")?;
            if !p.valid()
                || Some(p.version)
                    != self
                        .projects
                        .get(&p.id)
                        .map_or(Some(1), |v| v.version.checked_add(1))
                || self.projects.get(&p.id).is_some_and(|v| v.deleted)
                || (p.version == 1 && p.deleted)
            {
                return Err("invalid project version history".into());
            }
            self.graph.check_project(&p).map_err(str::to_owned)?;
            self.graph.put_project(&p);
            self.projects.insert(p.id.clone(), p);
        } else if c.kind == "todo_series" {
            let series: TodoSeries = serde_json::from_value(c.snapshot.clone())
                .context("invalid todo series history")?;
            if !series.valid()
                || Some(series.version)
                    != self
                        .todo_series
                        .get(&series.id)
                        .map_or(Some(1), |previous| previous.version.checked_add(1))
                || self
                    .todo_series
                    .get(&series.id)
                    .is_some_and(|previous| previous.deleted)
                || (series.version == 1 && series.deleted)
            {
                return Err("invalid todo series version history".into());
            }
            self.graph
                .check_todo_series(&series)
                .map_err(str::to_owned)?;
            self.graph.put_todo_series(&series);
            self.todo_series.insert(series.id.clone(), series);
        } else {
            let t: Todo =
                serde_json::from_value(c.snapshot.clone()).context("invalid todo history")?;
            self.graph.check_todo(&t).map_err(str::to_owned)?;
            self.graph.put_todo(&t);
            self.todos.insert(t.id.clone(), t);
        }
        Ok(())
    }
}

pub(super) fn validate_projects(c: &Connection) -> Result<(), String> {
    no_violations(
        c,
        "SELECT count(*) FROM time_projects p LEFT JOIN object_changes s ON s.project_id=p.id AND s.version=p.version WHERE s.sequence IS NULL OR s.project_data IS NOT p.data OR s.deleted IS NOT p.deleted OR p.version!=(SELECT max(version) FROM object_changes WHERE project_id=p.id)",
    )?;
    no_violations(
        c,
        "SELECT count(*) FROM todo_series t LEFT JOIN object_changes s ON s.todo_series_id=t.id AND s.version=t.version WHERE s.sequence IS NULL OR s.todo_series_data IS NOT t.data OR s.deleted IS NOT t.deleted OR t.version!=(SELECT max(version) FROM object_changes WHERE todo_series_id=t.id)",
    )?;
    no_violations(
        c,
        "SELECT count(*) FROM object_changes s LEFT JOIN todo_series t ON t.id=s.todo_series_id WHERE s.entity_type='todo_series' AND t.id IS NULL",
    )?;
    let changes=c.prepare("SELECT sequence,entity_type,coalesce(project_id,todo_id,todo_series_id),receipt_namespace,version,deleted,title,completed,deadline,plan,relations,project_data,
        todo_extra_plans,todo_completed_at,todo_source,todo_skipped,todo_series_data FROM object_changes WHERE entity_type IN('project','todo','todo_series') ORDER BY sequence").context("cannot read relation history")?
        .query_map([],|r|{
            let kind:String=r.get(1)?;
            let encoded:Option<String>=r.get(11)?;
            let snapshot=if kind=="project" {
                let data:Option<ProjectData>=encoded.as_deref().map(serde_json::from_str).transpose().map_err(|_|rusqlite::Error::InvalidQuery)?;
                if data.as_ref().map(serde_json::to_string).transpose().map_err(|_|rusqlite::Error::InvalidQuery)?!=encoded {return Err(rusqlite::Error::InvalidQuery);}
                json!(Project{id:r.get(2)?,version:r.get(4)?,deleted:r.get(5)?,data})
            } else if kind=="todo_series" {
                let encoded:Option<String> = r.get(16)?;
                let data:Option<SeriesData>=encoded.as_deref().map(serde_json::from_str).transpose().map_err(|_|rusqlite::Error::InvalidQuery)?;
                if data.as_ref().map(serde_json::to_string).transpose().map_err(|_|rusqlite::Error::InvalidQuery)?!=encoded {return Err(rusqlite::Error::InvalidQuery);}
                json!(TodoSeries{id:r.get(2)?,version:r.get(4)?,deleted:r.get(5)?,data})
            } else {
                let parse=|i|->rusqlite::Result<Value>{
                    Ok(r.get::<_,Option<String>>(i)?.map(|s|serde_json::from_str(&s).map_err(|_|rusqlite::Error::InvalidQuery)).transpose()?.unwrap_or(Value::Null))
                };
                let mut t=json!({"id":r.get::<_,String>(2)?,"version":r.get::<_,i64>(4)?,"deleted":r.get::<_,bool>(5)?,"title":r.get::<_,Option<String>>(6)?,"completed":r.get::<_,Option<bool>>(7)?});
                for (i,key) in [(8,"deadline"),(9,"plan"),(10,"relations")] {let v=parse(i)?;if !v.is_null(){t[key]=v;}}
                let extra_plans = parse(12)?; if !extra_plans.is_null() { t["extra_plans"] = extra_plans; }
                if let Some(completed_at) = r.get::<_,Option<String>>(13)? { t["completed_at"] = json!(completed_at); }
                let source = parse(14)?; if !source.is_null() { t["source"] = source; }
                if r.get::<_,Option<bool>>(15)? == Some(true) { t["skipped"] = json!(true); }
                t
            };
            Ok(Change{sequence:r.get(0)?,kind,id:r.get(2)?,device:r.get(3)?,snapshot})
        }).context("cannot decode relation history")?.collect::<rusqlite::Result<Vec<_>>>().context("invalid relation history")?;
    let high: i64 = c
        .query_row(
            "SELECT coalesce(max(sequence),0) FROM object_changes",
            [],
            |r| r.get(0),
        )
        .context("invalid high watermark")?;
    let mut state = State::default();
    let mut offset = 0;
    let mut stmt=c.prepare("SELECT 'project',receipt_namespace,request_id,request_json,response_status,response_json,reference_sequence FROM project_requests
        UNION ALL SELECT 'todo',receipt_namespace,request_id,request_json,response_status,response_json,reference_sequence FROM todo_requests
        UNION ALL SELECT 'todo_series',receipt_namespace,request_id,request_json,response_status,response_json,reference_sequence FROM todo_series_requests ORDER BY 7").context("cannot inspect relation receipts")?;
    let mut rows = stmt.query([]).context("cannot read relation receipts")?;
    while let Some(row) = rows.next().context("cannot read relation receipt")? {
        let kind: String = row.get(0).context("invalid kind")?;
        let device: String = row.get(1).context("invalid device")?;
        let key: String = row.get(2).context("invalid key")?;
        let canonical: String = row.get(3).context("invalid command")?;
        let status: u16 = row.get(4).context("invalid status")?;
        let response: Value =
            serde_json::from_str(&row.get::<_, String>(5).context("invalid response")?)
                .context("invalid response JSON")?;
        let reference: i64 = row.get(6).context("invalid reference")?;
        if !valid_id(&device) || !(0..=high).contains(&reference) {
            return Err("invalid relation reference sequence".into());
        }
        while offset < changes.len() && changes[offset].sequence <= reference {
            state.advance(&changes[offset])?;
            offset += 1;
        }
        if kind == "todo_series" {
            let request: SeriesMutation =
                serde_json::from_str(&canonical).context("invalid todo series request")?;
            if !request.valid()
                || request.request_id != key
                || serde_json::to_string(&request).context("invalid command")? != canonical
            {
                return Err("invalid todo series request".into());
            }
            let current = state.todo_series.get(&request.todo_series_id);
            let mut actual_todo = None;
            let effect = if let SeriesOperation::Materialize { date, .. } = &request.operation {
                actual_todo = state
                    .todos
                    .get(&occurrence_id(&request.todo_series_id, date));
                request
                    .materialize(current, actual_todo)
                    .and_then(|(todo, existing)| {
                        if !existing {
                            state.graph.check_todo(&todo)?;
                        }
                        Ok(("todo", todo.id.clone(), json!(todo), existing))
                    })
            } else {
                let has_instances = state.todos.values().any(|todo| {
                    todo.source
                        .as_ref()
                        .is_some_and(|source| source.series_id == request.todo_series_id)
                });
                request.apply(current, has_instances).and_then(|series| {
                    state.graph.check_todo_series(&series)?;
                    Ok(("todo_series", series.id.clone(), json!(series), false))
                })
            };
            match effect {
                Ok((effect_kind, id, snapshot, existing)) => {
                    if existing {
                        if status != 200
                            || response != json!({"todo":snapshot,"sequence":null,"existing":true})
                        {
                            return Err("invalid existing todo occurrence receipt".into());
                        }
                    } else {
                        let change = changes
                            .get(offset)
                            .ok_or("missing todo series success history")?;
                        if status != 200
                            || change.sequence != reference + 1
                            || change.kind != effect_kind
                            || change.id != id
                            || change.device != device
                            || change.snapshot != snapshot
                            || response != json!({effect_kind:snapshot,"sequence":change.sequence})
                        {
                            return Err("todo series success and history disagree".into());
                        }
                    }
                }
                Err(code) => {
                    let mut expected = json!({"error":code,"current":current});
                    if code == "occurrence_already_materialized" {
                        expected["todo"] = json!(actual_todo);
                    }
                    if code == "version_exhausted" || status != 409 || response != expected {
                        return Err("invalid todo series conflict".into());
                    }
                }
            }
            continue;
        }
        let (id, current, effect) = if kind == "project" {
            let request: ProjectMutation =
                serde_json::from_str(&canonical).context("invalid project request")?;
            if !request.valid()
                || request.request_id != key
                || serde_json::to_string(&request).context("invalid command")? != canonical
            {
                return Err("invalid project request".into());
            }
            let current = state.projects.get(&request.project_id);
            let effect = request.apply(current).and_then(|p| {
                state.graph.check_project(&p)?;
                Ok(json!(p))
            });
            (request.project_id, json!(current), effect)
        } else {
            let request: TodoMutation =
                serde_json::from_str(&canonical).context("invalid todo request")?;
            if !request.valid()
                || request.request_id != key
                || serde_json::to_string(&request).context("invalid command")? != canonical
            {
                return Err("invalid todo request".into());
            }
            let current = state.todos.get(&request.todo_id);
            let effect = request.apply(current).and_then(|t| {
                state.graph.check_todo(&t)?;
                Ok(json!(t))
            });
            (request.todo_id, json!(current), effect)
        };
        match effect {
            Ok(snapshot) => {
                let change = changes
                    .get(offset)
                    .ok_or("missing relation success history")?;
                if status != 200
                    || change.sequence != reference + 1
                    || change.kind != kind
                    || change.id != id
                    || change.device != device
                    || change.snapshot != snapshot
                    || response != json!({kind:snapshot,"sequence":change.sequence})
                {
                    return Err("relation success and history disagree".into());
                }
            }
            Err(code) => {
                if code == "version_exhausted"
                    || status != 409
                    || response != json!({"error":code,"current":current})
                {
                    return Err("invalid relation conflict".into());
                }
            }
        }
    }
    while offset < changes.len() {
        state.advance(&changes[offset])?;
        offset += 1;
    }
    Ok(())
}
