//! Per-tool success payloads plus a common structured error envelope.
use super::*;

fn array(items: Value) -> Value {
    json!({"type":"array","items":items})
}
fn reference() -> Value {
    object(
        json!({"as_of":string(),"today":date(),"time_zone":string()}),
        &["as_of", "today", "time_zone"],
    )
}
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
fn time_snapshot(kind: &str) -> Value {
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
fn success_data(name: &str, writes: bool) -> Value {
    let seq = integer(0, i64::MAX);
    let boolean = json!({"type":"boolean"});
    let any_object = json!({"type":"object"});
    let money = object(
        json!({"exact":string(),"display":string()}),
        &["exact", "display"],
    );
    let balances = json!({"type":"object","additionalProperties":nullable(money.clone())});
    if name.starts_with("mail_") {
        return super::mail::success(name, writes);
    }
    if name.starts_with("material_") {
        return super::material::success(name, writes);
    }
    if name == "vault_status" {
        return object(
            json!({"initialized":boolean,"item_count":seq,"unresolved_conflict_count":seq,"lock_state":{"const":"unknown"},"sequence":seq}),
            &[
                "initialized",
                "item_count",
                "unresolved_conflict_count",
                "lock_state",
                "sequence",
            ],
        );
    }
    if name == "conflict_decide" {
        return object(
            json!({"saved":{"const":true},"decision_id":id(),"conflict_id":id()}),
            &["saved", "decision_id", "conflict_id"],
        );
    }
    if name == "conflict_apply" {
        return object(
            json!({"decision_id":id(),"conflict_id":id(),"result":{"type":"object"}}),
            &["decision_id", "conflict_id", "result"],
        );
    }
    if name == "conflict_list" {
        return object(
            json!({"conflict_api_version":{"const":1},"next_after":nullable(id()),"has_more":boolean,"conflicts":array(object(json!({"id":id(),"entity_type":choices(&["record","todo","event","series","finance","project","todo_series","vault","mail","material"]),"entity_id":id(),"client_id":id(),"request_id":id(),"reason":string(),"resolved":boolean}),&["id","entity_type","entity_id","client_id","request_id","reason","resolved"]))}),
            &[
                "conflict_api_version",
                "next_after",
                "has_more",
                "conflicts",
            ],
        );
    }
    if name == "conflict_get" {
        return object(
            json!({"conflict_api_version":{"const":1},"conflict":object(json!({"id":id(),"client_id":id(),"entity_type":choices(&["record","todo","event","series","finance","project","todo_series","vault","mail","material"]),"entity_id":id(),"request_id":id(),"generation":string(),"base_version":seq,"base":nullable(any_object.clone()),"command":any_object,"local":any_object,"remote":nullable(any_object.clone()),"current":nullable(any_object.clone()),"occurrence_local":nullable(time_snapshot("todo")),"occurrence_remote":nullable(time_snapshot("todo")),"occurrence_current":nullable(time_snapshot("todo")),"reason":string(),"resolved":boolean,"base_available":boolean,"browser_required":boolean,"decisions":array(object(json!({"id":id(),"client_id":id(),"decision":any_object,"status":{"enum":[null,200,409]},"result":nullable(any_object)}),&["id","client_id","decision","status","result"]))}),&["id","client_id","entity_type","entity_id","request_id","generation","base_version","base","command","local","remote","current","reason","resolved","base_available","decisions"])}),
            &["conflict_api_version", "conflict"],
        );
    }
    if matches!(name, "operation_status" | "retry_operation") {
        return any_object;
    }
    if writes {
        if name == "todo_series_materialize" {
            return object(
                json!({"todo":time_snapshot("todo"),"sequence":nullable(integer(1,i64::MAX)),"existing":{"const":true}}),
                &["todo", "sequence"],
            );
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
        return if let Some(field) = field {
            object(
                json!({field:time_snapshot(field),"sequence":integer(1,i64::MAX)}),
                &[field, "sequence"],
            )
        } else {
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
        };
    }
    match name {
        "connection_status" => object(
            json!({"device":object(json!({"device_id":id(),"sync_generation":string(),"sync_protocol":{"const":crate::core::sync::PROTOCOL},"acknowledged_cursor":seq,"baseline_required":boolean}),&["device_id","sync_generation","sync_protocol","acknowledged_cursor","baseline_required"]),
            "pinned_generation":string(),"reference":reference(),"reference_sequence":seq,"allow_writes":boolean,"writes_ready":boolean,"baseline_complete":boolean,"cursor":seq,"snapshot_count":seq,"pending_request_id":nullable(id())}),
            &[
                "device",
                "pinned_generation",
                "reference",
                "reference_sequence",
                "allow_writes",
                "writes_ready",
                "baseline_complete",
                "cursor",
                "snapshot_count",
                "pending_request_id",
            ],
        ),
        "baseline_sync" => object(
            json!({"complete":boolean,"pages":seq,"applied":seq,"cursor":seq,"snapshot_count":seq,"links_complete":boolean,"next_tool":{"const":"baseline_sync"}}),
            &[
                "complete",
                "pages",
                "applied",
                "cursor",
                "snapshot_count",
                "links_complete",
            ],
        ),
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
pub(super) fn schema(name: &str, writes: bool) -> Value {
    let mut schema = object(
        json!({"outcome":choices(&["read","confirmed","failed","unknown","blocked"]),"summary":string(),
        "data":{"type":["object","null"]},"error":{"type":["string","null"]}}),
        &["outcome", "summary", "data", "error"],
    );
    schema["$schema"] = json!("https://json-schema.org/draft/2020-12/schema");
    schema["allOf"] = json!([{"if":{"properties":{"outcome":{"enum":["read","confirmed"]}}},"then":{"properties":{"data":success_data(name,writes)}}}]);
    schema
}
