//! Schedule tool definitions, field schemas, and result contracts.
use super::*;
use crate::modules::time::dates::{MAX_NEW_INTERVAL, MAX_STORED_INTERVAL};

fn plan() -> Value {
    json!({"oneOf":[timed_plan(), object(json!({"date":date()}), &["date"])]})
}
fn timed_plan() -> Value {
    object(
        json!({"start_at":string(),"end_at":string(),"time_zone":string()}),
        &["start_at", "end_at", "time_zone"],
    )
}
fn time() -> Value {
    json!({"oneOf":[
        object(json!({"type":{"const":"timed"},"start_at":string(),"end_at":string(),"time_zone":string()}), &["type","start_at","end_at","time_zone"]),
        deadline(),
        object(json!({"type":{"const":"all_day"},"start_date":date(),"end_date":date()}), &["type","start_date","end_date"])
    ]})
}
fn event(patch: bool) -> Value {
    let mut schema = object(
        json!({"title":string(),"description":nullable(string()),"location":nullable(string()),"time":time()}),
        if patch { &[] } else { &["title", "time"] },
    );
    schema["minProperties"] = json!(1);
    schema
}
fn deadline() -> Value {
    json!({"oneOf":[object(json!({"type":{"const":"date"},"date":date()}), &["type","date"]),
        object(json!({"type":{"const":"instant"},"at":string(),"time_zone":string()}), &["type","at","time_zone"])]})
}
fn relations() -> Value {
    object(
        json!({"parent_id":nullable(id()),"primary_project_id":nullable(id()),"project_ids":{"type":"array","items":id(),"uniqueItems":true,"maxItems":100}}),
        &["parent_id", "primary_project_id", "project_ids"],
    )
}
fn project(patch: bool) -> Value {
    let mut s = object(
        json!({"kind":choices(&["project","period"]),"title":string(),"description":nullable(string()),"start_date":nullable(date()),"end_date":nullable(date()),"parent_id":nullable(id())}),
        if patch { &[] } else { &["kind", "title"] },
    );
    s["minProperties"] = json!(1);
    s
}
fn todo(patch: bool) -> Value {
    let mut schema = object(
        json!({"title":string(),"completed":{"type":"boolean"},"completed_at":nullable(string()),"deadline":nullable(deadline()),"plan":nullable(plan()),"extra_plans":{"type":"array","items":timed_plan(),"maxItems":31},"relations":nullable(relations())}),
        if patch { &[] } else { &["title"] },
    );
    schema["minProperties"] = json!(1);
    schema
}
fn todo_series(patch: bool, interval: RuleInterval) -> Value {
    let mut schema = object(
        json!({"start_date":date(),"rule":rule(interval),"title":string(),"relations":nullable(relations()),"ended_on":nullable(date())}),
        if patch {
            &[]
        } else {
            &["start_date", "rule", "title"]
        },
    );
    schema["minProperties"] = json!(1);
    schema
}
enum RuleInterval {
    Create,
    Update,
    Snapshot,
}

fn rule(mode: RuleInterval) -> Value {
    let mut interval = integer(
        1,
        i64::from(match mode {
            RuleInterval::Create => MAX_NEW_INTERVAL,
            RuleInterval::Update | RuleInterval::Snapshot => MAX_STORED_INTERVAL,
        }),
    );
    interval["description"] = json!(match mode {
        RuleInterval::Create => "按频率选择 1–11 个周期。",
        RuleInterval::Update =>
            "改动间隔时须为 1–11；仅可原样沿用该系列已保存的 12–1000。可省略整个 rule 以沿用。",
        RuleInterval::Snapshot => "已保存的间隔；历史系列可能为 12–1000。",
    });
    object(
        json!({"frequency":choices(&["daily","weekly","monthly","yearly"]),"interval":interval,
        "weekdays":{"type":"array","items":integer(1,7),"uniqueItems":true,"maxItems":7},
        "ending":{"oneOf":[object(json!({"type":{"const":"never"}}), &["type"]),
            object(json!({"type":{"const":"count"},"count":integer(1,1_000_000)}), &["type","count"]),
            object(json!({"type":{"const":"until"},"date":date()}), &["type","date"])]}}),
        &["frequency", "interval", "weekdays", "ending"],
    )
}

pub(super) fn add_tools(c: &mut Catalog) {
    add_query_tools(c);
    add_write_tools(c);
}

fn add_query_tools(c: &mut Catalog) {
    add(
        c,
        "calendar_query",
        "按明确 IANA 显示时区和半开日期窗口（1–366 天）查询日历，保留类别、字面关键词、完整结果及明确超限。",
        false,
        object(
            json!({"start_date":date(),"end_date":date(),"time_zone":string(),"categories":string(),"q":string()}),
            &["start_date", "end_date", "time_zone"],
        ),
    );
    add(
        c,
        "resolve_time",
        "解析本地日期时间和 IANA 时区，返回全部明确偏移候选；DST 缺口拒绝，歧义须由用户选择。",
        false,
        object(
            json!({"local":string(),"time_zone":string()}),
            &["local", "time_zone"],
        ),
    );
    for (name, desc) in [
        ("event_get", "读取单次事件完整数据和版本。"),
        (
            "todo_get",
            "读取待办完整计划、截止、完成、父任务、主要归属、多关联和版本。",
        ),
        (
            "project_get",
            "读取项目／时期日期、父级和版本；任务用 todo_list 的 project_id 查询。",
        ),
        (
            "series_get",
            "读取整个重复系列规则与全部例外；版本属于整组。",
        ),
        ("series_exceptions", "读取所有单次例外及原位置/默认时间。"),
    ] {
        add(c, name, desc, false, object(json!({"id":id()}), &["id"]));
    }
    add(
        c,
        "todo_list",
        "查询全部/未完成/已完成及独立计划/截止筛选；使用日期筛选须明确 IANA 时区。超限整体失败。",
        false,
        object(
            json!({"status":choices(&["all","incomplete","completed","skipped"]),"due":choices(&["all","today","overdue","future","none"]),"plan":choices(&["all","today","none"]),"time_zone":string(),"project_id":id(),"parent_id":id(),"include_recurring":{"type":"boolean"},"start_date":date(),"end_date":date()}),
            &[],
        ),
    );
    add(
        c,
        "series_list",
        "分页发现活重复系列（ID seek），可按字面关键词；has_more/next_after 不代表全部已读。",
        false,
        object(
            json!({"after":id(),"limit":integer(1,100),"q":string()}),
            &[],
        ),
    );
    add(
        c,
        "series_instance_get",
        "读取稳定 position 的单次重复实例；取消或 DST 缺口可返回不存在。",
        false,
        object(
            json!({"id":id(),"position":integer(0,4_000_000)}),
            &["id", "position"],
        ),
    );
}

fn add_write_tools(c: &mut Catalog) {
    add(
        c,
        "todo_series_get",
        "读取重复待办系列模板和版本；已物化任务独立保存。",
        false,
        object(json!({"id":id()}), &["id"]),
    );
    add(
        c,
        "todo_series_list",
        "分页读取重复待办系列；has_more 为 true 时继续 after。",
        false,
        object(
            json!({"after":id(),"limit":integer(1,100),"q":string()}),
            &[],
        ),
    );
    add(
        c,
        "todo_series_occurrences",
        "只读预览明确半开日期范围内尚未物化的重复待办，范围1–366天；不会创建任务。",
        false,
        object(
            json!({"start_date":date(),"end_date":date()}),
            &["start_date", "end_date"],
        ),
    );
    write(
        c,
        "todo_series_create",
        "创建日期重复待办模板，每次处理会保存独立任务；不会批量写入任务。",
        json!({"data":todo_series(false, RuleInterval::Create)}),
        &["data"],
        false,
        true,
    );
    write(
        c,
        "todo_series_update",
        "修改模板仅影响未物化实例；已有实例后起始日期和规则锁定，需结束旧系列并新建以换规则。",
        json!({"patch":todo_series(true, RuleInterval::Update)}),
        &["patch"],
        false,
        false,
    );
    write(
        c,
        "todo_series_end",
        "结束指定日期之后未物化的重复待办；已有任务保持不变。",
        json!({"date":date()}),
        &["date"],
        true,
        false,
    );
    write(
        c,
        "todo_series_delete",
        "删除系列并移除所有未物化预览；已有任务及其历史保留。",
        json!({}),
        &[],
        true,
        false,
    );
    write(
        c,
        "todo_series_materialize",
        "按查看时的系列版本将某次预览保存为唯一普通任务并打开、完成或跳过；complete必须给completed_at。已存在时只有open可直接读取。",
        json!({"date":date(),"action":choices(&["open","complete","skip"]),"completed_at":nullable(string())}),
        &["date", "action"],
        false,
        false,
    );
    write(
        c,
        "todo_skip",
        "明确跳过或恢复未完成的重复任务实例；完成前须先恢复。普通任务不能跳过。",
        json!({"skipped":{"type":"boolean"}}),
        &["skipped"],
        true,
        false,
    );
    add(
        c,
        "project_list",
        "列出项目／时期完整数据，包含父级；不由项目日期修改任务。",
        false,
        object(json!({}), &[]),
    );
    write(
        c,
        "project_create",
        "创建可选单端、双端或无日期的项目／时期，可指定父级。",
        json!({"data":project(false)}),
        &["data"],
        false,
        true,
    );
    write(
        c,
        "project_update",
        "修改项目／时期或移动父级；不得形成循环，日期不改变任务。",
        json!({"patch":project(true)}),
        &["patch"],
        false,
        false,
    );
    write(
        c,
        "project_delete",
        "永久删除项目／时期；存在子级或任务引用时拒绝，须先明确移动或解除关系。",
        json!({}),
        &[],
        true,
        false,
    );
    write(
        c,
        "event_create",
        "创建活动安排或关键节点。活动填写起止时间，节点填写日期或具体时刻。",
        json!({"data":event(false)}),
        &["data"],
        false,
        true,
    );
    write(
        c,
        "event_update",
        "局部修改单次事件；time 如修改须完整且有明确偏移。",
        json!({"patch":event(true)}),
        &["patch"],
        false,
        false,
    );
    write(
        c,
        "todo_create",
        "原子创建待办及可选独立计划/截止、父任务、主要归属与多关联。子任务不继承归属或日期。",
        json!({"data":todo(false)}),
        &["data"],
        false,
        true,
    );
    write(
        c,
        "todo_update",
        "原子局部修改待办标题、完成、计划、截止和关系。父子独立完成；relations 成组替换，null 解除全部关系，未提供字段保留。",
        json!({"patch":todo(true)}),
        &["patch"],
        false,
        false,
    );
    write(
        c,
        "series_create",
        "创建现有 daily/weekly/monthly/yearly 重复系列。",
        json!({"data":event(false),"rule":rule(RuleInterval::Create)}),
        &["data", "rule"],
        false,
        true,
    );
    let mut series_patch = object(
        json!({"event":event(true),"rule":rule(RuleInterval::Update)}),
        &[],
    );
    series_patch["minProperties"] = json!(1);
    write(
        c,
        "series_update",
        "仅整组修改：存在例外时完整时间/规则锁定，元信息修改保留全部例外。必须 scope=series。",
        json!({"scope":{"const":"series"},"patch":series_patch}),
        &["scope", "patch"],
        false,
        false,
    );
    write(
        c,
        "series_instance_update",
        "仅这一次修改，position 保持身份；不改整组或未来实例。",
        json!({"scope":{"const":"instance"},"position":integer(0,4_000_000),"patch":event(true)}),
        &["scope", "position", "patch"],
        false,
        false,
    );
    for (name, desc) in [
        ("series_instance_cancel", "仅取消这一次；保存可恢复的例外。"),
        (
            "series_instance_restore",
            "明确移除这一次例外，恢复按整组规则推导；不是恢复已删除父系列。",
        ),
    ] {
        write(
            c,
            name,
            desc,
            json!({"scope":{"const":"instance"},"position":integer(0,4_000_000)}),
            &["scope", "position"],
            true,
            false,
        );
    }
    for (name, desc) in [
        ("event_delete", "永久删除单次事件。"),
        (
            "todo_delete",
            "永久删除待办；存在子任务时拒绝，先移动或解除父子关系。",
        ),
        ("series_delete", "永久删除整组及全部实例。"),
    ] {
        let fields = if name == "series_delete" {
            json!({"scope":{"const":"series"}})
        } else {
            json!({})
        };
        write(
            c,
            name,
            desc,
            fields,
            if name == "series_delete" {
                &["scope"]
            } else {
                &[]
            },
            true,
            false,
        );
    }
}

pub(super) fn time_snapshot(kind: &str) -> Value {
    let mut props =
        json!({"id":string(),"version":integer(1,i64::MAX),"deleted":{"type":"boolean"}});
    if kind == "todo" {
        props["title"] = nullable(string());
        props["completed"] = nullable(json!({"type":"boolean"}));
        props["deadline"] = deadline();
        props["plan"] = plan();
        props["extra_plans"] = json!({"type":"array","items":timed_plan(),"maxItems":31});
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
                json!({"event":event(false),"rule":rule(RuleInterval::Snapshot),"exceptions":array(object(json!({"position":integer(0,4_000_000),"cancelled":{"type":"boolean"},"data":nullable(event(false))}),&["position","cancelled","data"]))}),
                &["event", "rule", "exceptions"],
            ))
        } else if kind == "todo_series" {
            nullable(todo_series(false, RuleInterval::Snapshot))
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
            props["rule"] = rule(RuleInterval::Snapshot);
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

pub(super) fn output_write(name: &str) -> Option<Value> {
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

pub(super) fn output_read(name: &str) -> Option<Value> {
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
            json!({"series":array(object(json!({"id":id(),"version":integer(1,i64::MAX),"title":string(),"time":time(),"rule":rule(RuleInterval::Snapshot),"exception_count":seq}),&["id","version","title","time","rule","exception_count"])),"has_more":boolean,"next_after":string()}),
            &["series", "has_more", "next_after"],
        ),
        _ => return None,
    })
}
