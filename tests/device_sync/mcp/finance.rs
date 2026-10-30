use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_sdk_finance_exact_accounts_transactions_budget_adjustment_and_deletion() {
    let f = Fixture::new();
    let header = f.add("mcp");
    let web = f.add("web");
    let mut server = Server::start(&f);
    let config = mcp_config(&f, &server.address, &header, "finance", true);
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    m.baseline().await;
    wallet(&m).await;
    assert_eq!(
        m.ok("finance_get", json!({"id":"wallet"})).await["finance"]["kind"],
        "account"
    );
    let account=m.ok("account_update",json!({"request_id":"rename","id":"wallet","base_version":1,"confirm":true,"patch":{"name":"new name"}})).await;
    assert_eq!(
        account["finance"]["data"]["currencies"][0]["initial"],
        "100"
    );
    assert_eq!(
        m.ok("finance_accounts", json!({"limit":1})).await["balances"]["usd"]["exact"],
        "10"
    );
    let created=m.ok("transaction_create",json!({"request_id":"tiny","id":"tiny","base_version":0,"data":transaction("0.00000001")})).await;
    let updated=m.ok("transaction_update",json!({"request_id":"tiny-edit","id":"tiny","base_version":1,"patch":{"note":"changed"}})).await;
    assert_eq!(
        updated["finance"]["data"]["from"],
        created["finance"]["data"]["from"]
    );
    assert_eq!(
        m.ok("finance_accounts", json!({})).await["balances"]["cny"]["exact"],
        "99.99999999"
    );
    let read = call(&f, &server, &web, "GET", "/finance/entries/tiny", None);
    assert_eq!(read.body["finance"], updated["finance"]);
    let query=m.ok("transaction_query",json!({"start_date":"2024-01-01","end_date":"2024-01-31","types":"expense","category":"分类","note":"changed","account":"wallet","currency":"CNY","exact_amount":"0.00000001","limit":1})).await;
    assert_eq!(query["total"], 1);
    assert_eq!(
        m.ok("finance_month", json!({"month":"2024-01"})).await["reference"]["time_zone"],
        "Asia/Hong_Kong"
    );
    assert!(
        m.ok("finance_categories", json!({})).await["categories"]
            .as_array()
            .unwrap()
            .contains(&json!("分类"))
    );
    let mut floating = transaction("1");
    floating["from"]["amount"] = json!(0.1);
    assert_eq!(
        m.call(
            "transaction_create",
            json!({"request_id":"float","id":"float","base_version":0,"data":floating})
        )
        .await["error"],
        "invalid_arguments"
    );
    let mut future = transaction("1");
    future["date"] = json!("9999-12-31");
    assert_eq!(
        m.call(
            "transaction_create",
            json!({"request_id":"future","id":"future","base_version":0,"data":future})
        )
        .await["outcome"],
        "failed"
    );
    let transfer = json!({"kind":"transfer","date":"2024-01-01","minute":"01:02","from":{"endpoint":"cny","amount":"1.00000001"},"to":{"endpoint":"usd","amount":"0.12345678"},"category":"","note":"","included_in_budget":false});
    m.ok(
        "transaction_create",
        json!({"request_id":"transfer","id":"transfer","base_version":0,"data":transfer}),
    )
    .await;
    m.ok(
        "transaction_delete",
        json!({"request_id":"transfer-delete","id":"transfer","base_version":1,"confirm":true}),
    )
    .await;
    m.ok(
        "transaction_delete",
        json!({"request_id":"tiny-delete","id":"tiny","base_version":2,"confirm":true}),
    )
    .await;
    for (name, key, version, limit) in [
        ("budget_create", "budget-create", 0, "1.00000001"),
        ("budget_update", "budget-edit", 1, "2.00000001"),
    ] {
        m.ok(name,json!({"request_id":key,"id":"budget","base_version":version,"data":{"month":"2024-01","currency":"CNY","limit":limit}})).await;
    }
    m.ok(
        "budget_delete",
        json!({"request_id":"budget-delete","id":"budget","base_version":2,"confirm":true}),
    )
    .await;
    let mut adjustment = json!({"request_id":"adjust","id":"adjustment","base_version":0,"endpoint":"cny","account_version":2,"expected_balance":"100","target_balance":"99.99999999","date":"2024-01-01","minute":"12:00","note":"核对","confirm":true});
    let a = m.ok("balance_adjust", adjustment.clone()).await;
    assert_eq!(a["finance"]["data"]["from"]["amount"], "0.00000001");
    assert_eq!(m.call("transaction_update",json!({"request_id":"wrong-kind","id":"adjustment","base_version":1,"patch":{"note":"no"}})).await["error"],"adjustment_requires_balance_adjust");
    adjustment["request_id"] = json!("adjust-zero");
    adjustment["base_version"] = json!(1);
    adjustment["expected_balance"] = json!("99.99999999");
    adjustment["target_balance"] = json!("100");
    assert_eq!(
        m.ok("balance_adjust", adjustment).await["finance"]["deleted"],
        true
    );
    m.ok(
        "account_delete",
        json!({"request_id":"account-delete","id":"wallet","base_version":2,"confirm":true}),
    )
    .await;
    let no=m.call("account_create",json!({"request_id":"cannot-revive","id":"wallet","base_version":0,"confirm":true,"data":{"name":"no","currencies":[{"id":"other","currency":"CNY","initial":"0","start_date":"0001-01-01"}]}})).await;
    assert_eq!(no["outcome"], "failed");
    m.close().await;
    f.assert_no_credentials_in_logs(&m.log, &[&header, &web]);
    assert!(!fs::read_to_string(&m.log).unwrap().contains("核对"));
    server.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_sdk_bills_manual_confirmation_returns_both_snapshots_and_keeps_facts() {
    let f = Fixture::new();
    let header = f.add("mcp");
    let web = f.add("web");
    let mut server = Server::start(&f);
    let config = mcp_config(&f, &server.address, &header, "bills", true);
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    m.baseline().await;
    wallet(&m).await;
    m.ok("bill_create",json!({"request_id":"bill","id":"bill","base_version":0,"start_month":"2024-01","terms":terms(31),"end_date":null})).await;
    let first = m
        .ok("bill_period_get", json!({"id":"bill","month":"2024-01"}))
        .await;
    assert_eq!(first["period"]["due_date"], "2024-01-31");
    assert_eq!(first["period"]["version"], 0);
    let feb = m
        .ok("bill_period_get", json!({"id":"bill","month":"2024-02"}))
        .await;
    assert_eq!(feb["period"]["due_date"], "2024-02-29");
    m.ok("bill_update",json!({"request_id":"bill-edit","id":"bill","base_version":1,"terms":terms(30),"end_date":null})).await;
    assert_eq!(
        m.ok("bill_period_get", json!({"id":"bill","month":"2024-01"}))
            .await["period"]["terms"]["day"],
        31
    );
    assert_eq!(
        m.ok("bill_list", json!({"limit":1})).await["plans"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    for status in ["pending", "due", "overdue", "future", "processed"] {
        m.ok(
            "bill_periods",
            json!({"status":status,"plan_id":"bill","limit":1}),
        )
        .await;
    }
    assert_eq!(
        f.count("SELECT count(*) FROM finance_entries WHERE kind='transaction'"),
        0
    );
    let p = m
        .ok("bill_period_get", json!({"id":"bill","month":"2024-01"}))
        .await;
    let confirm = json!({"request_id":"confirm","id":p["period"]["id"],"base_version":0,"plan_id":"bill","plan_version":2,"month":"2024-01","account_version":1,"transaction":transaction("0.00000001"),"confirm":true});
    let mut no = confirm.clone();
    no.as_object_mut().unwrap().remove("confirm");
    assert_eq!(
        m.call("bill_confirm", no).await["error"],
        "invalid_arguments"
    );
    let result = m.ok("bill_confirm", confirm.clone()).await;
    assert_eq!(result["changes"].as_array().unwrap().len(), 2);
    assert_eq!(result["changes"][0]["finance"]["kind"], "transaction");
    assert_eq!(result["changes"][1]["finance"]["kind"], "bill_period");
    assert_eq!(m.ok("bill_confirm", confirm).await, result);
    let id = result["changes"][0]["finance"]["id"].as_str().unwrap();
    let independent = call(
        &f,
        &server,
        &web,
        "GET",
        &format!("/finance/entries/{id}"),
        None,
    );
    assert_eq!(independent.body["finance"], result["changes"][0]["finance"]);
    m.ok("transaction_update",json!({"request_id":"associated-edit","id":id,"base_version":1,"patch":{"note":"关联修改"}})).await;
    m.ok(
        "transaction_delete",
        json!({"request_id":"associated-delete","id":id,"base_version":2,"confirm":true}),
    )
    .await;
    assert_eq!(
        m.ok("bill_period_get", json!({"id":"bill","month":"2024-01"}))
            .await["period"]["status"],
        "transaction_deleted"
    );
    let feb = m
        .ok("bill_period_get", json!({"id":"bill","month":"2024-02"}))
        .await;
    m.ok("bill_skip",json!({"request_id":"skip","id":feb["period"]["id"],"base_version":0,"plan_id":"bill","plan_version":2,"month":"2024-02","confirm":true})).await;
    m.ok(
        "bill_end",
        json!({"request_id":"end","id":"bill","base_version":2,"confirm":true}),
    )
    .await;
    m.ok(
        "bill_delete",
        json!({"request_id":"delete","id":"bill","base_version":3,"confirm":true}),
    )
    .await;
    assert_eq!(
        m.ok("bill_period_get", json!({"id":"bill","month":"2024-01"}))
            .await["period"]["status"],
        "transaction_deleted"
    );
    assert_eq!(
        m.ok(
            "bill_periods",
            json!({"status":"processed","plan_id":"bill"})
        )
        .await["periods"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    m.close().await;
    server.stop();
}
