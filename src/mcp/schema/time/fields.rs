use super::super::*;

pub(in crate::mcp::schema) fn plan() -> Value {
    object(
        json!({"start_at":string(),"end_at":string(),"time_zone":string()}),
        &["start_at", "end_at", "time_zone"],
    )
}
pub(in crate::mcp::schema) fn time() -> Value {
    json!({"oneOf":[
        object(json!({"type":{"const":"timed"},"start_at":string(),"end_at":string(),"time_zone":string()}), &["type","start_at","end_at","time_zone"]),
        object(json!({"type":{"const":"all_day"},"start_date":date(),"end_date":date()}), &["type","start_date","end_date"])
    ]})
}
pub(in crate::mcp::schema) fn event(patch: bool) -> Value {
    let mut schema = object(
        json!({"title":string(),"description":nullable(string()),"location":nullable(string()),"time":time()}),
        if patch { &[] } else { &["title", "time"] },
    );
    schema["minProperties"] = json!(1);
    schema
}
pub(in crate::mcp::schema) fn deadline() -> Value {
    json!({"oneOf":[object(json!({"type":{"const":"date"},"date":date()}), &["type","date"]),
        object(json!({"type":{"const":"instant"},"at":string(),"time_zone":string()}), &["type","at","time_zone"])]})
}
pub(in crate::mcp::schema) fn relations() -> Value {
    object(
        json!({"parent_id":nullable(id()),"primary_project_id":nullable(id()),"project_ids":{"type":"array","items":id(),"uniqueItems":true,"maxItems":100}}),
        &["parent_id", "primary_project_id", "project_ids"],
    )
}
pub(in crate::mcp::schema) fn project(patch: bool) -> Value {
    let mut s = object(
        json!({"kind":choices(&["project","period"]),"title":string(),"description":nullable(string()),"start_date":nullable(date()),"end_date":nullable(date()),"parent_id":nullable(id())}),
        if patch { &[] } else { &["kind", "title"] },
    );
    s["minProperties"] = json!(1);
    s
}
pub(in crate::mcp::schema) fn todo(patch: bool) -> Value {
    let mut schema = object(
        json!({"title":string(),"completed":{"type":"boolean"},"completed_at":nullable(string()),"deadline":nullable(deadline()),"plan":nullable(plan()),"extra_plans":{"type":"array","items":plan(),"maxItems":31},"relations":nullable(relations())}),
        if patch { &[] } else { &["title"] },
    );
    schema["minProperties"] = json!(1);
    schema
}
pub(in crate::mcp::schema) fn todo_series(patch: bool) -> Value {
    let mut schema = object(
        json!({"start_date":date(),"rule":rule(),"title":string(),"relations":nullable(relations()),"ended_on":nullable(date())}),
        if patch {
            &[]
        } else {
            &["start_date", "rule", "title"]
        },
    );
    schema["minProperties"] = json!(1);
    schema
}
pub(in crate::mcp::schema) fn rule() -> Value {
    object(
        json!({"frequency":choices(&["daily","weekly","monthly","yearly"]),"interval":integer(1,1000),
        "weekdays":{"type":"array","items":integer(1,7),"uniqueItems":true,"maxItems":7},
        "ending":{"oneOf":[object(json!({"type":{"const":"never"}}), &["type"]),
            object(json!({"type":{"const":"count"},"count":integer(1,1_000_000)}), &["type","count"]),
            object(json!({"type":{"const":"until"},"date":date()}), &["type","date"])]}}),
        &["frequency", "interval", "weekdays", "ending"],
    )
}
