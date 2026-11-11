//! Schedule snapshots, calendar projections and read/write result contracts.
use super::*;

pub(super) fn time_snapshot(kind: &str) -> Value {
    let mut props =
        json!({"id":string(),"version":integer(1,i64::MAX),"deleted":{"type":"boolean"}});
    if kind == "todo" {
        props["title"] = nullable(string());
        props["completed"] = nullable(json!({"type":"boolean"}));
        props["deadline"] = deadline();
        props["plan"] = plan();
        props["extra_plans"] = json!({"type":"array","items":plan(),"maxItems":31});
        props["completed_at"] = string();
        props["relations"] = relations();
        props["source"] = object(
            json!({"series_id":id(),"nominal_date":date(),"series_version":integer(1,i64::MAX)}),
            &["series_id", "nominal_date", "series_version"],
        );
        props["skipped"] = json!({"const":true});
        object(props, &["id", "version", "deleted", "title", "completed"])
    } else {
        props["data"] = if kind == "series" {
            nullable(object(
                json!({"event":event(false),"rule":rule(),"exceptions":array(object(json!({"position":integer(0,4_000_000),"cancelled":{"type":"boolean"},"data":nullable(event(false))}),&["position","cancelled","data"]))}),
                &["event", "rule", "exceptions"],
            ))
        } else if kind == "todo_series" {
            nullable(todo_series(false))
        } else if kind == "project" {
            nullable(project(false))
        } else {
            nullable(event(false))
        };
        if kind == "event" {
            props["series_id"] = id();
            props["position"] = integer(0, 4_000_000);
            props["nominal_date"] = date();
            props["exception"] = json!({"type":"boolean"});
            props["rule"] = rule();
        }
        object(props, &["id", "version", "deleted", "data"])
    }
}
fn todo_occurrence() -> Value {
    object(
        json!({"todo_id":id(),"series_id":id(),"series_version":integer(1,i64::MAX),"nominal_date":date(),"title":string(),"deadline":deadline(),"relations":nullable(relations()),"virtual":{"const":true}}),
        &[
            "todo_id",
            "series_id",
            "series_version",
            "nominal_date",
            "title",
            "deadline",
            "virtual",
        ],
    )
}
fn todo_plan_projection() -> Value {
    let mut schema = time_snapshot("todo");
    schema["properties"]["plan_index"] = integer(0, 31);
    schema["properties"]["execution_plan"] = plan();
    schema
}

pub(super) fn write(name: &str) -> Option<Value> {
    if name == "todo_series_materialize" {
        return Some(object(
            json!({"todo":time_snapshot("todo"),"sequence":nullable(integer(1,i64::MAX)),"existing":{"const":true}}),
            &["todo", "sequence"],
        ));
    }
    let field = if name.starts_with("todo_series_") {
        Some("todo_series")
    } else if name.starts_with("todo_") {
        Some("todo")
    } else if name.starts_with("project_") {
        Some("project")
    } else if name.starts_with("event_") {
        Some("event")
    } else if name.starts_with("series_") {
        Some("series")
    } else {
        None
    };
    field.map(|field| {
        object(
            json!({field:time_snapshot(field),"sequence":integer(1,i64::MAX)}),
            &[field, "sequence"],
        )
    })
}

pub(super) fn read(name: &str) -> Option<Value> {
    let seq = integer(0, i64::MAX);
    let boolean = json!({"type":"boolean"});
    Some(match name {
        "resolve_time" => object(
            json!({"candidates":array(object(json!({"instant":string(),"offset_time":string()}),&["instant","offset_time"]))}),
            &["candidates"],
        ),
        "calendar_query" => object(
            json!({"events":array(time_snapshot("event")),"todos":array(time_snapshot("todo")),"todo_plans":array(todo_plan_projection()),"todo_occurrences":array(todo_occurrence()),"start_date":date(),"end_date":date(),"time_zone":string()}),
            &[
                "events",
                "todos",
                "todo_plans",
                "start_date",
                "end_date",
                "time_zone",
            ],
        ),
        "event_get" => object(json!({"event":time_snapshot("event")}), &["event"]),
        "project_get" => object(json!({"project":time_snapshot("project")}), &["project"]),
        "project_list" => object(
            json!({"projects":array(time_snapshot("project"))}),
            &["projects"],
        ),
        "todo_get" => object(json!({"todo":time_snapshot("todo")}), &["todo"]),
        "todo_list" => object(
            json!({"todos":array(time_snapshot("todo")),"reference":reference(),"occurrences":array(todo_occurrence())}),
            &["todos"],
        ),
        "todo_series_get" => object(
            json!({"todo_series":time_snapshot("todo_series"),"rule_locked":boolean}),
            &["todo_series", "rule_locked"],
        ),
        "todo_series_list" => object(
            json!({"todo_series":array(time_snapshot("todo_series")),"has_more":boolean,"next_after":nullable(string())}),
            &["todo_series", "has_more", "next_after"],
        ),
        "todo_series_occurrences" => object(
            json!({"occurrences":array(todo_occurrence()),"start_date":date(),"end_date":date()}),
            &["occurrences", "start_date", "end_date"],
        ),
        "series_get" => object(json!({"series":time_snapshot("series")}), &["series"]),
        "series_instance_get" => object(json!({"instance":time_snapshot("event")}), &["instance"]),
        "series_exceptions" => object(
            json!({"series":time_snapshot("series"),"positions":array(object(json!({"position":seq,"nominal_date":date(),"default_time":nullable(time())}),&["position","nominal_date","default_time"]))}),
            &["series", "positions"],
        ),
        "series_list" => object(
            json!({"series":array(object(json!({"id":id(),"version":integer(1,i64::MAX),"title":string(),"time":time(),"rule":rule(),"exception_count":seq}),&["id","version","title","time","rule","exception_count"])),"has_more":boolean,"next_after":string()}),
            &["series", "has_more", "next_after"],
        ),
        _ => return None,
    })
}
