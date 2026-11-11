use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_todo_execution_rejects_inconsistent_patches_and_recreates_completed_candidate() {
    let f = Fixture::new();
    let header = f.add("mcp");
    let web = f.add("web");
    let mut server = Server::start(&f);
    let config = mcp_config(&f, &server.address, &header, "execution", true);
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    m.baseline().await;
    let original = m
        .ok(
            "todo_create",
            json!({"request_id":"seed","id":"task","base_version":0,"data":{"title":"task"}}),
        )
        .await;
    let plan = json!({"start_at":"2026-11-10T01:00:00.000000001Z","end_at":"2026-11-10T02:00:00.000000002Z","time_zone":"UTC"});
    let extra = json!({"start_at":"2026-11-11T03:00:00.000000003Z","end_at":"2026-11-11T04:00:00.000000004Z","time_zone":"UTC"});
    let completed_at = "2026-11-12T05:06:07.123456789Z";
    for (request, patch, error) in [
        (
            "missing-plan",
            json!({"extra_plans":[extra]}),
            "invalid_todo_plans",
        ),
        (
            "not-completed",
            json!({"completed_at":completed_at}),
            "invalid_completion_time",
        ),
    ] {
        let failed = m
            .call(
                "todo_update",
                json!({"request_id":request,"id":"task","base_version":1,"patch":patch}),
            )
            .await;
        assert_eq!(failed["outcome"], "failed");
        assert_eq!(failed["error"], error);
        assert_eq!(failed["data"]["http_status"], 400);
        assert_eq!(
            call(&f, &server, &web, "GET", "/todos/task", None).body["todo"],
            original["todo"]
        );
    }
    let done = m.ok("todo_update", json!({"request_id":"done","id":"task","base_version":1,"patch":{"completed":true,"completed_at":completed_at,"plan":plan,"extra_plans":[extra],"deadline":{"type":"date","date":"2026-11-12"}}})).await;
    assert_eq!(
        call(
            &f,
            &server,
            &web,
            "DELETE",
            "/todos/task",
            Some(&json!({"request_id":"remote-delete","base_version":2}))
        )
        .status,
        200
    );
    let conflict = m.call("todo_update", json!({"request_id":"local-edit","id":"task","base_version":2,"patch":{"title":"completed local candidate"}})).await;
    assert_eq!(conflict["error"], "todo_deleted");
    let conflicts = m.ok("conflict_list", json!({})).await;
    assert_eq!(conflicts["conflicts"].as_array().unwrap().len(), 1);
    let id = conflicts["conflicts"][0]["id"].clone();
    let review = m.ok("conflict_get", json!({"id":id})).await;
    assert_eq!(review["conflict"]["base"], done["todo"]);
    assert_eq!(review["conflict"]["current"]["deleted"], true);
    m.ok("conflict_decide", json!({"request_id":"recreate","id":id,"expected_version":3,"choice":"recreate_local","new_id":"recreated","confirm":true})).await;
    m.ok(
        "conflict_apply",
        json!({"request_id":"apply","id":id,"decision_id":"recreate","confirm":true}),
    )
    .await;
    let mut expected = done["todo"].clone();
    expected["id"] = json!("recreated");
    expected["version"] = json!(1);
    expected["title"] = json!("completed local candidate");
    assert_eq!(
        m.ok("todo_get", json!({"id":"recreated"})).await["todo"],
        expected
    );
    assert_eq!(
        call(&f, &server, &web, "GET", "/todos/recreated", None).body["todo"],
        expected
    );
    assert_eq!(
        f.count("SELECT count(*) FROM todos WHERE id='task' AND deleted=1 AND version=3"),
        1
    );
    assert_eq!(
        m.ok("conflict_get", json!({"id":id})).await["conflict"]["resolved"],
        true
    );
    m.close().await;
    server.stop();
}
