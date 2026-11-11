//! Exact-money snapshots, bill projections and finance result contracts.
use super::*;

fn typed(mut schema: Value, tag: &str) -> Value {
    schema["properties"]["type"] = json!({"const":tag});
    schema["required"]
        .as_array_mut()
        .unwrap()
        .push(json!("type"));
    schema
}
fn finance_snapshot() -> Value {
    let mut tx = transaction(false);
    tx["properties"]["kind"] = choices(&["income", "expense", "transfer", "adjustment"]);
    let revision = object(
        json!({"from_month":month(),"terms":terms(),"end_date":nullable(date())}),
        &["from_month", "terms", "end_date"],
    );
    let plan_data = object(
        json!({"start_month":month(),"revisions":array(revision),"ended_on":nullable(date())}),
        &["start_month", "revisions", "ended_on"],
    );
    let period_data = object(
        json!({"plan_id":id(),"month":month(),"due_date":date(),"plan_version":integer(1,i64::MAX),"terms":terms(),"handled_at":string(),
        "handling":{"oneOf":[object(json!({"status":{"const":"skipped"}}),&["status"]),object(json!({"status":{"const":"confirmed"},"transaction_id":id(),"actual":transaction(false)}),&["status","transaction_id","actual"])]}}),
        &[
            "plan_id",
            "month",
            "due_date",
            "plan_version",
            "terms",
            "handled_at",
            "handling",
        ],
    );
    let data = json!({"oneOf":[typed(account(false),"account"),typed(tx,"transaction"),
        typed(object(json!({"month":month(),"currency":string(),"limit":amount()}),&["month","currency","limit"]),"budget"),typed(plan_data,"bill_plan"),typed(period_data,"bill_period")]});
    object(
        json!({"id":id(),"version":integer(1,i64::MAX),"kind":choices(&["account","transaction","budget","bill_plan","bill_period"]),
        "deleted":{"type":"boolean"},"created_at":string(),"updated_at":string(),"data":nullable(data)}),
        &[
            "id",
            "version",
            "kind",
            "deleted",
            "created_at",
            "updated_at",
            "data",
        ],
    )
}
fn period_projection() -> Value {
    object(
        json!({"id":id(),"plan_id":id(),"month":month(),"due_date":date(),"terms":terms(),"status":choices(&["future","due","overdue","skipped","confirmed","transaction_deleted"]),
        "version":integer(0,1),"plan_version":integer(1,i64::MAX),"original_plan_version":integer(1,i64::MAX),"plan_deleted":{"type":"boolean"},
        "finance":nullable(finance_snapshot()),"transaction":nullable(finance_snapshot()),"default_endpoint_valid":{"type":"boolean"},"default_account_version":nullable(integer(1,i64::MAX))}),
        &[
            "id",
            "plan_id",
            "month",
            "due_date",
            "terms",
            "status",
            "version",
            "plan_version",
            "original_plan_version",
            "plan_deleted",
            "finance",
            "transaction",
            "default_endpoint_valid",
            "default_account_version",
        ],
    )
}

pub(super) fn write(name: &str) -> Value {
    let seq = integer(0, i64::MAX);
    let boolean = json!({"type":"boolean"});
    let mut response = object(
        json!({"finance":nullable(finance_snapshot()),"sequence":nullable(integer(1,i64::MAX)),"reference_sequence":seq,"unchanged":boolean,
                "changes":array(object(json!({"sequence":integer(1,i64::MAX),"finance":finance_snapshot()}),&["sequence","finance"]))}),
        &["finance", "sequence", "reference_sequence"],
    );
    if matches!(
        name,
        "bill_create" | "bill_update" | "bill_end" | "bill_skip" | "bill_confirm"
    ) {
        response["required"]
            .as_array_mut()
            .unwrap()
            .push(json!("changes"));
    }
    if name == "bill_confirm" {
        response["properties"]["changes"]["minItems"] = json!(2);
        response["properties"]["changes"]["maxItems"] = json!(2);
    }
    response
}

pub(super) fn read(name: &str) -> Value {
    let seq = integer(0, i64::MAX);
    let boolean = json!({"type":"boolean"});
    let money = object(
        json!({"exact":string(),"display":string()}),
        &["exact", "display"],
    );
    let balances = json!({"type":"object","additionalProperties":nullable(money.clone())});
    match name {
        "finance_get" => object(
            json!({"finance":finance_snapshot(),"balances":balances,"reference_sequence":seq}),
            &["finance", "balances", "reference_sequence"],
        ),
        "finance_accounts" => object(
            json!({"accounts":array(finance_snapshot()),"balances":balances,"has_more":boolean,"next_after":nullable(id()),"reference":reference(),"reference_sequence":seq}),
            &[
                "accounts",
                "balances",
                "has_more",
                "next_after",
                "reference",
                "reference_sequence",
            ],
        ),
        "transaction_query" => object(
            json!({"transactions":array(finance_snapshot()),"total":seq,"daily":array(object(json!({"date":date(),"currencies":array(object(json!({"currency":string(),"income":money,"expense":money}),&["currency"]))}),&["date","currencies"])),"has_more":boolean,"next_offset":seq,"reference_sequence":seq,"reference":reference()}),
            &[
                "transactions",
                "total",
                "daily",
                "has_more",
                "next_offset",
                "reference_sequence",
                "reference",
            ],
        ),
        "finance_month" => object(
            json!({"month":month(),"currencies":array(object(json!({"currency":string(),"income":money,"expense":money,"net":money,"budget_used":money,"budget":nullable(finance_snapshot()),"remaining":nullable(money.clone())}),&["currency","income","expense","net","budget_used","budget","remaining"])),"categories":array(object(json!({"currency":string(),"category":string(),"kind":choices(&["income","expense"]),"amount":money}),&["currency","category","kind","amount"])),"reference_sequence":seq,"reference":reference()}),
            &[
                "month",
                "currencies",
                "categories",
                "reference_sequence",
                "reference",
            ],
        ),
        "finance_categories" => object(json!({"categories":array(string())}), &["categories"]),
        "bill_list" => object(
            json!({"plans":array(finance_snapshot()),"has_more":boolean,"next_after":nullable(id()),"reference":reference(),"reference_sequence":seq}),
            &[
                "plans",
                "has_more",
                "next_after",
                "reference",
                "reference_sequence",
            ],
        ),
        "bill_period_get" => object(
            json!({"period":period_projection(),"plan":finance_snapshot(),"reference":reference(),"reference_sequence":seq}),
            &["period", "plan", "reference", "reference_sequence"],
        ),
        "bill_periods" => object(
            json!({"periods":array(period_projection()),"has_more":boolean,"next":nullable(object(json!({"after_date":date(),"after_id":id()}),&["after_date","after_id"])),"reference":reference(),"reference_sequence":seq,"bounds":object(json!({"start_date":date(),"end_date":date()}),&["start_date","end_date"]),"examined":seq,"status":choices(&["pending","due","overdue","future","processed"])}),
            &[
                "periods",
                "has_more",
                "next",
                "reference",
                "reference_sequence",
                "bounds",
                "examined",
                "status",
            ],
        ),
        _ => unreachable!("every tool has an output contract"),
    }
}
