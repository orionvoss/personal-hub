use super::super::*;

pub(super) fn add_tools(c: &mut Catalog) {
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
        json!({"data":todo_series(false)}),
        &["data"],
        false,
        true,
    );
    write(
        c,
        "todo_series_update",
        "修改模板仅影响未物化实例；已有实例后起始日期和规则锁定，需结束旧系列并新建以换规则。",
        json!({"patch":todo_series(true)}),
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
        "创建定时或全天单次事件。",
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
        json!({"data":event(false),"rule":rule()}),
        &["data", "rule"],
        false,
        true,
    );
    let mut series_patch = object(json!({"event":event(true),"rule":rule()}), &[]);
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
