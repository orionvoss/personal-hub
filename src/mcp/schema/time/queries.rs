use super::super::*;

pub(super) fn add_tools(c: &mut Catalog) {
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
