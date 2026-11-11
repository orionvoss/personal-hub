//! Exact-money, account and recurring-bill input contracts.
use super::*;

pub(super) fn transaction(patch: bool) -> Value {
    let leg = object(
        json!({"endpoint":id(),"amount":amount()}),
        &["endpoint", "amount"],
    );
    let mut schema = object(
        json!({"kind":choices(&["income","expense","transfer"]),"date":date(),
        "minute":{"type":"string","pattern":"^[0-9]{2}:[0-9]{2}$"},"from":nullable(leg.clone()),"to":nullable(leg),
        "category":string(),"note":string(),"included_in_budget":{"type":"boolean"}}),
        if patch {
            &[]
        } else {
            &[
                "kind",
                "date",
                "minute",
                "from",
                "to",
                "category",
                "note",
                "included_in_budget",
            ]
        },
    );
    schema["minProperties"] = json!(1);
    schema
}
pub(super) fn terms() -> Value {
    object(
        json!({"name":string(),"day":integer(1,31),"kind":choices(&["income","expense"]),
        "currency":choices(&["CNY","GBP","USD","EUR","JPY","HKD","SGD","AUD"]),"endpoint":id(),
        "amount":amount(),"category":string(),"note":string(),"included_in_budget":{"type":"boolean"}}),
        &[
            "name",
            "day",
            "kind",
            "currency",
            "endpoint",
            "amount",
            "category",
            "note",
            "included_in_budget",
        ],
    )
}
pub(super) fn account(patch: bool) -> Value {
    let currency = object(
        json!({"id":id(),"currency":choices(&["CNY","GBP","USD","EUR","JPY","HKD","SGD","AUD"]),
        "initial":amount(),"start_date":date()}),
        &["id", "currency", "initial", "start_date"],
    );
    let mut schema = object(
        json!({"name":string(),"currencies":{"type":"array","items":currency,"minItems":1,"maxItems":8}}),
        if patch { &[] } else { &["name", "currencies"] },
    );
    schema["minProperties"] = json!(1);
    schema
}

pub(super) fn add_tools(c: &mut Catalog) {
    add(
        c,
        "finance_get",
        "读取账户/交易/预算/周期计划完整权威与版本；账户含精确余额。",
        false,
        object(json!({"id":id()}), &["id"]),
    );
    for (name, desc) in [
        (
            "transaction_delete",
            "永久删除真实交易并撤销其实际贡献；已确认账期不重新开放。",
        ),
        (
            "account_delete",
            "永久删除父账户；仍有活交易引用时正式 API 拒绝。",
        ),
        ("budget_delete", "永久删除预算。"),
        (
            "bill_delete",
            "永久删除周期计划及全部未处理期；处理事实和交易保留。",
        ),
        ("bill_end", "不可恢复地结束计划，今天及以前的待处理期保留。"),
    ] {
        write(c, name, desc, json!({}), &[], true, false);
    }
    add(
        c,
        "finance_accounts",
        "分页查询父账户、稳定币种端点和精确余额；检查每页 reference_sequence，不拼接不同读取基准。",
        false,
        object(json!({"after":id(),"limit":integer(1,100)}), &[]),
    );
    add(
        c,
        "transaction_query",
        "AND 组合筛选及完整匹配 daily/total；一页不是全部。offset>0 必须带首个 reference_sequence 的 at_sequence。",
        false,
        object(
            json!({"start_date":date(),"end_date":date(),"types":string(),"category":string(),"note":string(),"account":id(),
            "currency":string(),"exact_amount":amount(),"min_amount":amount(),"max_amount":amount(),"offset":integer(0,100_000),"limit":integer(1,100),"at_sequence":integer(0,i64::MAX)}),
            &[],
        ),
    );
    add(
        c,
        "finance_month",
        "读取完整月收支、分类、预算；八币种分开，exact 字符串可用于后续输入，display 不可回写。",
        false,
        object(json!({"month":month()}), &["month"]),
    );
    add(
        c,
        "finance_categories",
        "查询实际活交易分类建议（含空分类），超限明确失败。",
        false,
        object(json!({}), &[]),
    );
    write(
        c,
        "transaction_create",
        "创建普通收入/支出/同币种或跨币种转账；精确金额字符串，实际日期不得晚于香港今天。",
        json!({"data":transaction(false)}),
        &["data"],
        false,
        true,
    );
    write(
        c,
        "transaction_update",
        "局部修改普通真实交易；不允许把专用调整伪装成普通交易。",
        json!({"patch":transaction(true)}),
        &["patch"],
        false,
        false,
    );
    write(
        c,
        "account_create",
        "创建父账户及 1–8 个精确币种开账配置，端点 ID 永久固定。",
        json!({"data":account(false)}),
        &["data"],
        true,
        true,
    );
    write(
        c,
        "account_update",
        "修改父账户名称或完整 currencies 配置；省略 currencies 保留原开账，不能更换既有端点身份。",
        json!({"patch":account(true)}),
        &["patch"],
        true,
        false,
    );
    for (name, create) in [("budget_create", true), ("budget_update", false)] {
        write(
            c,
            name,
            "设置指定月/币种的精确正数预算；月币种唯一性由正式 API 检查。",
            json!({"data":object(json!({"month":month(),"currency":string(),"limit":amount()}),&["month","currency","limit"])}),
            &["data"],
            false,
            create,
        );
    }
    // Adjustment may create, update, or delete itself when its delta becomes zero.
    let mut adjust = object(
        json!({"request_id":id(),"id":id(),"base_version":integer(0,i64::MAX),"endpoint":id(),
        "account_version":integer(1,i64::MAX),"expected_balance":amount(),"target_balance":amount(),"date":date(),"minute":string(),"note":string(),"confirm":{"const":true}}),
        &[
            "request_id",
            "id",
            "base_version",
            "endpoint",
            "account_version",
            "expected_balance",
            "target_balance",
            "date",
            "minute",
            "note",
            "confirm",
        ],
    );
    adjust["description"] = json!("显式核对端点/父账户版本和当前精确余额，不猜测目标余额。");
    add(
        c,
        "balance_adjust",
        "专用余额核对调整；显式 confirm=true、父账户版本及预期余额。零差额可能 unchanged 或删除旧调整。",
        true,
        adjust,
    );
    add(
        c,
        "bill_list",
        "分页查询周期计划（含已结束）；after 页必须带 at_sequence，include_deleted 可查看永久删除状态。",
        false,
        object(
            json!({"after":id(),"limit":integer(1,100),"include_deleted":{"type":"boolean"},"at_sequence":integer(0,i64::MAX)}),
            &[],
        ),
    );
    add(
        c,
        "bill_periods",
        "查询未来/到期/逾期/待处理/已处理账期，查询不入账。后续页带 next 游标、at_sequence、at_today；未给结束的 future 可持续分页。",
        false,
        object(
            json!({"status":choices(&["pending","due","overdue","future","processed"]),"plan_id":id(),"start_date":date(),"end_date":date(),
            "limit":integer(1,100),"after_date":date(),"after_id":id(),"at_sequence":integer(0,i64::MAX),"at_today":date()}),
            &[],
        ),
    );
    add(
        c,
        "bill_period_get",
        "读取单期、计划版本、到期状态、原始处理事实及当前关联交易（包括交易已删除）。",
        false,
        object(json!({"id":id(),"month":month()}), &["id", "month"]),
    );
    write(
        c,
        "bill_create",
        "创建每月周期计划，未来允许；不会自动生成交易。",
        json!({"start_month":month(),"terms":terms(),"end_date":nullable(date())}),
        &["start_month", "terms", "end_date"],
        false,
        true,
    );
    write(
        c,
        "bill_update",
        "编辑周期计划：完整 terms/end_date，从下月或更远首期生效，过去规则原样保留。",
        json!({"terms":terms(),"end_date":nullable(date())}),
        &["terms", "end_date"],
        false,
        false,
    );
    // id is the stable period ID read from bill_period_get; base_version is zero.
    for (name, desc) in [
        (
            "bill_confirm",
            "用户明确要求后确认到期/逾期单期，原子生成实际交易与永久处理事实；返回两个连续快照。",
        ),
        ("bill_skip", "不可撤销地跳过到期/逾期单期；不产生交易。"),
    ] {
        let mut fields = json!({"plan_id":id(),"plan_version":integer(1,i64::MAX),"month":month()});
        let req = if name == "bill_confirm" {
            fields["account_version"] = integer(1, i64::MAX);
            fields["transaction"] = transaction(false);
            vec![
                "plan_id",
                "plan_version",
                "month",
                "account_version",
                "transaction",
            ]
        } else {
            vec!["plan_id", "plan_version", "month"]
        };
        write(c, name, desc, fields, &req, true, true);
    }
}
