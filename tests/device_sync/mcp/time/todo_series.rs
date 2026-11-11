use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_sdk_recurring_todos_materialize_skip_and_preserve_series_conflicts() {
    let f = Fixture::new();
    let header = f.add("mcp");
    let web = f.add("web");
    let mut server = Server::start(&f);
    let config = mcp_config(&f, &server.address, &header, "todo-series", true);
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    m.baseline().await;
    let series = m.ok("todo_series_create", json!({"request_id":"repeat-create","id":"repeat","base_version":0,"data":{"title":"月末核对","start_date":"2026-01-31","rule":rule()}})).await;
    assert_eq!(series["todo_series"]["version"], 1);
    let list = m.ok("todo_series_list", json!({"limit":1})).await;
    assert_eq!(list["todo_series"][0]["id"], "repeat");
    let previews = m
        .ok(
            "todo_series_occurrences",
            json!({"start_date":"2026-02-01","end_date":"2026-04-01"}),
        )
        .await;
    assert_eq!(previews["occurrences"].as_array().unwrap().len(), 2);
    assert_eq!(previews["occurrences"][0]["nominal_date"], "2026-02-28");
    let create = json!({"request_id":"repeat-skip","id":"repeat","base_version":1,"date":"2026-02-28","action":"skip"});
    let skipped = m.ok("todo_series_materialize", create.clone()).await;
    assert_eq!(m.ok("todo_series_materialize", create).await, skipped);
    let id = skipped["todo"]["id"].as_str().unwrap();
    assert_eq!(skipped["todo"]["skipped"], true);
    assert_eq!(skipped["todo"]["source"]["series_version"], 1);
    let opened=m.ok("todo_series_materialize",json!({"request_id":"repeat-open","id":"repeat","base_version":1,"date":"2026-02-28","action":"open"})).await;
    assert_eq!(opened["existing"], true);
    assert!(opened["sequence"].is_null());
    m.ok("todo_skip",json!({"request_id":"repeat-restore","id":id,"base_version":1,"skipped":false,"confirm":true})).await;
    let done=m.ok("todo_update",json!({"request_id":"repeat-done","id":id,"base_version":2,"patch":{"completed":true,"completed_at":"2026-02-28T10:00:00.123456789Z"}})).await;
    assert_eq!(done["todo"]["source"], skipped["todo"]["source"]);
    let mut remote = series["todo_series"]["data"].clone();
    remote["title"] = json!("网页标题");
    assert_eq!(
        call(
            &f,
            &server,
            &web,
            "PUT",
            "/todo-series/repeat",
            Some(&json!({"request_id":"web-title","base_version":1,"data":remote}))
        )
        .status,
        200
    );
    assert_eq!(m.call("todo_series_update",json!({"request_id":"repeat-stale","id":"repeat","base_version":1,"patch":{"title":"本地标题"}})).await["error"],"version_conflict");
    let conflicts = m.ok("conflict_list", json!({})).await;
    let conflict_id = conflicts["conflicts"][0]["id"].as_str().unwrap();
    let details = m.ok("conflict_get", json!({"id":conflict_id})).await;
    assert_eq!(details["conflict"]["base"]["data"]["title"], "月末核对");
    assert_eq!(details["conflict"]["local"]["data"]["title"], "本地标题");
    m.ok("conflict_decide",json!({"request_id":"repeat-decision","id":conflict_id,"expected_version":2,"choice":"use_local","confirm":true})).await;
    m.ok("conflict_apply",json!({"request_id":"repeat-apply","id":conflict_id,"decision_id":"repeat-decision","confirm":true})).await;
    let current = m.ok("todo_series_get", json!({"id":"repeat"})).await;
    assert_eq!(current["todo_series"]["data"]["title"], "本地标题");
    let calendar = m
        .ok(
            "calendar_query",
            json!({"start_date":"2026-03-01","end_date":"2026-04-01","time_zone":"UTC"}),
        )
        .await;
    assert_eq!(calendar["todo_occurrences"][0]["title"], "本地标题");
    m.ok("todo_series_end",json!({"request_id":"repeat-end","id":"repeat","base_version":3,"date":"2026-02-28","confirm":true})).await;
    let remaining = m
        .ok(
            "todo_series_occurrences",
            json!({"start_date":"2026-03-01","end_date":"2026-04-01"}),
        )
        .await;
    assert!(remaining["occurrences"].as_array().unwrap().is_empty());
    m.baseline().await;
    let saved = m.ok("todo_get", json!({"id":id})).await;
    assert_eq!(saved["todo"], done["todo"]);
    m.ok("todo_update",json!({"request_id":"reopen-for-conflict","id":id,"base_version":3,"patch":{"completed":false}})).await;
    assert_eq!(
        call(
            &f,
            &server,
            &web,
            "PUT",
            &format!("/todos/{id}/skip"),
            Some(&json!({"request_id":"remote-skip","base_version":4,"skipped":true}))
        )
        .status,
        200
    );
    assert_eq!(m.call("todo_update",json!({"request_id":"local-title","id":id,"base_version":4,"patch":{"title":"保留本地未跳过候选"}})).await["error"],"version_conflict");
    let conflicts = m.ok("conflict_list", json!({})).await;
    let conflict_id = conflicts["conflicts"][0]["id"].as_str().unwrap();
    m.ok("conflict_decide",json!({"request_id":"skip-choice","id":conflict_id,"expected_version":5,"choice":"use_local","confirm":true})).await;
    m.ok("conflict_apply",json!({"request_id":"skip-apply","id":conflict_id,"decision_id":"skip-choice","confirm":true})).await;
    let resolved = m.ok("todo_get", json!({"id":id})).await;
    assert_eq!(resolved["todo"]["title"], "保留本地未跳过候选");
    assert_eq!(resolved["todo"]["completed"], false);
    assert!(resolved["todo"].get("skipped").is_none());
    assert_eq!(resolved["todo"]["source"], skipped["todo"]["source"]);
    m.close().await;
    server.stop();
}
