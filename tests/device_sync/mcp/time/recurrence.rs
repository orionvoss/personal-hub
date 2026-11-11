use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_sdk_series_explicit_whole_instance_scopes_restore_and_tombstones() {
    let f = Fixture::new();
    let header = f.add("mcp");
    let mut server = Server::start(&f);
    let config = mcp_config(&f, &server.address, &header, "series", true);
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    m.baseline().await;
    m.ok("series_create",json!({"request_id":"series","id":"series","base_version":0,"data":event("系列"),"rule":rule()})).await;
    assert_eq!(
        m.ok("series_get", json!({"id":"series"})).await["series"]["version"],
        1
    );
    let list = m.ok("series_list", json!({"limit":1})).await;
    assert_eq!(list["series"].as_array().unwrap().len(), 1);
    assert_eq!(m.call("series_update",json!({"request_id":"missing-scope","id":"series","base_version":1,"patch":{"event":{"title":"no"}}})).await["error"],"invalid_arguments");
    m.ok("series_instance_update",json!({"request_id":"once","id":"series","base_version":1,"scope":"instance","position":0,"patch":{"title":"仅这次"}})).await;
    let once = m
        .ok("series_instance_get", json!({"id":"series","position":0}))
        .await;
    assert_eq!(once["instance"]["id"], "s:series:0");
    assert_eq!(once["instance"]["data"]["title"], "仅这次");
    m.ok("series_update",json!({"request_id":"whole","id":"series","base_version":2,"scope":"series","patch":{"event":{"title":"整组新标题"}}})).await;
    assert_eq!(
        m.ok("series_instance_get", json!({"id":"series","position":0}))
            .await["instance"]["data"]["title"],
        "仅这次"
    );
    let mut new_rule = rule();
    new_rule["frequency"] = json!("yearly");
    let locked=m.call("series_update",json!({"request_id":"locked","id":"series","base_version":3,"scope":"series","patch":{"rule":new_rule}})).await;
    assert_eq!(locked["outcome"], "failed");
    assert_eq!(locked["error"], "series_schedule_locked");
    m.ok("series_instance_cancel",json!({"request_id":"cancel","id":"series","base_version":3,"scope":"instance","position":1,"confirm":true})).await;
    assert_eq!(
        m.ok("series_exceptions", json!({"id":"series"})).await["series"]["data"]["exceptions"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    m.ok("series_instance_restore",json!({"request_id":"restore","id":"series","base_version":4,"scope":"instance","position":0,"confirm":true})).await;
    assert_eq!(
        m.ok("series_instance_get", json!({"id":"series","position":0}))
            .await["instance"]["data"]["title"],
        "整组新标题"
    );
    m.ok("series_delete",json!({"request_id":"delete","id":"series","base_version":5,"scope":"series","confirm":true})).await;
    assert_eq!(m.call("series_instance_restore",json!({"request_id":"no-revive","id":"series","base_version":6,"scope":"instance","position":1,"confirm":true})).await["error"],"series_deleted");
    m.close().await;
    server.stop();
}
