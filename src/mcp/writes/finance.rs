use super::*;

impl Session {
    pub(super) async fn prepare_finance(
        &mut self,
        tool: &str,
        a: &Value,
    ) -> Result<(String, String, Value), Fault> {
        let id = a["id"].as_str().unwrap();
        let mut body = json!({"request_id":a["request_id"],"base_version":a["base_version"]});
        let method = "POST";
        let path = "/finance/commands".into();
        body["id"] = a["id"].clone();
        let creating = a["base_version"] == 0;
        let current = if !creating {
            self.current(&format!("/finance/entries/{id}"), "finance", a)
                .await?
        } else {
            Value::Null
        };
        let expected = if tool.starts_with("account_") {
            "account"
        } else if tool.starts_with("budget_") {
            "budget"
        } else if tool.starts_with("bill_") {
            "bill_plan"
        } else {
            "transaction"
        };
        if !creating && current["kind"] != expected {
            return Err(Fault::local("wrong_entity_kind"));
        }
        let operation = match tool {
            "transaction_create" | "account_create" | "budget_create" | "budget_update" => {
                let mut data = a["data"].clone();
                data["type"] = json!(expected);
                json!({"type":"put","data":data})
            }
            "transaction_update" | "account_update" => {
                if tool == "transaction_update" && current["data"]["kind"] == "adjustment" {
                    return Err(Fault::local("adjustment_requires_balance_adjust"));
                }
                let data = schema::merge(&current["data"], &a["patch"]);
                json!({"type":"put","data":data})
            }
            "transaction_delete" | "account_delete" | "budget_delete" | "bill_delete" => {
                json!({"type":"delete"})
            }
            "bill_create" => {
                json!({"type":"create_bill","start_month":a["start_month"],"terms":a["terms"],"end_date":a["end_date"]})
            }
            "bill_update" => {
                json!({"type":"edit_bill","terms":a["terms"],"end_date":a["end_date"]})
            }
            "bill_end" => json!({"type":"end_bill"}),
            "balance_adjust" => {
                if !creating && current["data"]["kind"] != "adjustment" {
                    return Err(Fault::local(
                        "ordinary_transaction_requires_transaction_update",
                    ));
                }
                let mut operation = schema::object_map(a);
                for key in ["request_id", "id", "base_version", "confirm"] {
                    operation.remove(key);
                }
                operation.insert("type".into(), json!("adjust"));
                Value::Object(operation)
            }
            "bill_confirm" | "bill_skip" => {
                let plan = a["plan_id"].as_str().unwrap();
                let month = a["month"].as_str().unwrap();
                let period = self
                    .http(
                        "GET",
                        &format!("/finance/bills/{plan}/periods/{month}"),
                        &[],
                        None,
                    )
                    .await?;
                if period["period"]["id"] != a["id"]
                    || period["period"]["plan_version"] != a["plan_version"]
                    || period["period"]["version"] != a["base_version"]
                {
                    return Err(conflict(period, tool));
                }
                let mut operation = json!({"type":if tool=="bill_confirm" {"confirm_bill"}else{"skip_bill"},"plan_id":a["plan_id"],"plan_version":a["plan_version"],"month":a["month"]});
                if tool == "bill_confirm" {
                    operation["account_version"] = a["account_version"].clone();
                    operation["transaction"] = a["transaction"].clone();
                }
                operation
            }
            _ => return Err(Fault::local("unknown_write_tool")),
        };
        body["operation"] = operation;

        Ok((method.into(), path, body))
    }
}
