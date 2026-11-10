//! Replay relation-sensitive requests at their actual shared reference sequence.
use super::{super::error::Context, database::no_violations};
use crate::modules::time::{
    projects::{Mutation as ProjectMutation, Project},
    relations::Graph,
    todo_series::{
        Mutation as SeriesMutation, Operation as SeriesOperation, TodoSeries, occurrence_id,
    },
    todos::{Mutation as TodoMutation, Todo},
};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::BTreeMap;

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
pub(super) fn validate(c: &Connection) -> Result<(), String> {
    no_violations(
        c,
        "SELECT count(*) FROM time_projects p LEFT JOIN sync_changes s ON s.project_id=p.id AND s.version=p.version WHERE s.sequence IS NULL OR s.project_data IS NOT p.data OR s.deleted IS NOT p.deleted OR p.version!=(SELECT max(version) FROM sync_changes WHERE project_id=p.id)",
    )?;
    let schema: i32 = c
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .context("invalid schema version")?;
    if schema >= 17 {
        no_violations(
            c,
            "SELECT count(*) FROM todo_series t LEFT JOIN sync_changes s ON s.todo_series_id=t.id AND s.version=t.version WHERE s.sequence IS NULL OR s.todo_series_data IS NOT t.data OR s.deleted IS NOT t.deleted OR t.version!=(SELECT max(version) FROM sync_changes WHERE todo_series_id=t.id)",
        )?;
        no_violations(
            c,
            "SELECT count(*) FROM sync_changes s LEFT JOIN todo_series t ON t.id=s.todo_series_id WHERE s.entity_type='todo_series' AND t.id IS NULL",
        )?;
    }
    let execution_columns = if schema >= 16 {
        "todo_extra_plans,todo_completed_at"
    } else {
        "NULL,NULL"
    };
    let recurrence_columns = if schema >= 17 {
        "todo_source,todo_skipped,todo_series_data"
    } else {
        "NULL,NULL,NULL"
    };
    let entity_id = if schema >= 17 {
        "coalesce(project_id,todo_id,todo_series_id)"
    } else {
        "coalesce(project_id,todo_id)"
    };
    let changes=c.prepare(&format!("SELECT sequence,entity_type,{entity_id},device_id,version,deleted,title,completed,deadline,plan,relations,project_data,{execution_columns},{recurrence_columns} FROM sync_changes WHERE entity_type IN('project','todo','todo_series') ORDER BY sequence")).context("cannot read relation history")?
        .query_map([],|r|{
            let kind:String=r.get(1)?;
            let encoded:Option<String>=r.get(11)?;
            let snapshot=if kind=="project" {
                let data:Option<crate::modules::time::projects::ProjectData>=encoded.as_deref().map(serde_json::from_str).transpose().map_err(|_|rusqlite::Error::InvalidQuery)?;
                if data.as_ref().map(serde_json::to_string).transpose().map_err(|_|rusqlite::Error::InvalidQuery)?!=encoded {return Err(rusqlite::Error::InvalidQuery);}
                json!(Project{id:r.get(2)?,version:r.get(4)?,deleted:r.get(5)?,data})
            } else if kind=="todo_series" {
                let encoded:Option<String> = r.get(16)?;
                let data:Option<crate::modules::time::todo_series::SeriesData>=encoded.as_deref().map(serde_json::from_str).transpose().map_err(|_|rusqlite::Error::InvalidQuery)?;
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
            "SELECT coalesce(max(sequence),0) FROM sync_changes",
            [],
            |r| r.get(0),
        )
        .context("invalid high watermark")?;
    let mut state = State::default();
    let mut offset = 0;
    let series_receipts = if schema >= 17 {
        " UNION ALL SELECT 'todo_series',device_id,request_id,request_json,response_status,response_json,reference_sequence FROM todo_series_requests"
    } else {
        ""
    };
    let mut stmt=c.prepare(&format!("SELECT 'project',device_id,request_id,request_json,response_status,response_json,reference_sequence FROM project_requests UNION ALL SELECT 'todo',device_id,request_id,request_json,response_status,response_json,reference_sequence FROM todo_requests WHERE reference_sequence IS NOT NULL{series_receipts} ORDER BY 7")).context("cannot inspect relation receipts")?;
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
        if !(0..=high).contains(&reference) {
            return Err("invalid relation reference sequence".into());
        }
        while offset < changes.len() && changes[offset].sequence <= reference {
            state.advance(&changes[offset])?;
            offset += 1;
        }
        if kind == "todo_series" {
            let request: SeriesMutation =
                serde_json::from_str(&canonical).context("invalid todo series request")?;
            if !crate::core::identity::valid_id(&device)
                || !request.valid()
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
                || (schema < 16 && request.scheduled())
                || (schema < 17 && request.recurring())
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
