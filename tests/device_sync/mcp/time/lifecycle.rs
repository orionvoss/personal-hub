use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_sdk_time_lifecycle_preserves_nanoseconds_nulls_dst_and_web_conflicts() {
    let f = Fixture::new();
    let header = f.add("mcp");
    let web = f.add("web");
    let mut server = Server::start(&f);
    let config = mcp_config(&f, &server.address, &header, "time", true);
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    m.baseline().await;
    let create = json!({"request_id":"event-create","id":"event","base_version":0,"data":event("private-body-marker")});
    let first = m.ok("event_create", create.clone()).await;
    assert_eq!(first["event"]["version"], 1);
    assert_eq!(m.ok("event_create", create.clone()).await, first);
    let mut different = create.clone();
    different["data"]["title"] = json!("different");
    assert_eq!(
        m.call("event_create", different).await["error"],
        "idempotency_key_reused"
    );
    let changed=m.ok("event_update",json!({"request_id":"event-update","id":"event","base_version":1,"patch":{"title":"new","location":null}})).await;
    assert_eq!(
        changed["event"]["data"]["time"],
        first["event"]["data"]["time"]
    );
    assert_eq!(
        changed["event"]["data"]["description"],
        "private-body-marker"
    );
    assert!(changed["event"]["data"]["location"].is_null());
    let read = call(&f, &server, &web, "GET", "/events/event", None);
    assert_eq!(read.body["event"], changed["event"]);
    let mut data = read.body["event"]["data"].clone();
    data["title"] = json!("normal-web-edit");
    assert_eq!(
        call(
            &f,
            &server,
            &web,
            "PUT",
            "/events/event",
            Some(&json!({"request_id":"web-update","base_version":2,"data":data}))
        )
        .status,
        200
    );
    let conflict=m.call("event_update",json!({"request_id":"stale","id":"event","base_version":2,"patch":{"title":"must not overwrite"}})).await;
    assert_eq!(conflict["error"], "version_conflict");
    assert_eq!(conflict["data"]["current"]["version"], 3);
    assert_eq!(conflict["data"]["reread_tool"], "event_get");
    let folds = m
        .ok(
            "resolve_time",
            json!({"local":"2024-11-03T01:30","time_zone":"America/New_York"}),
        )
        .await;
    assert_eq!(folds["candidates"].as_array().unwrap().len(), 2);
    assert_eq!(
        m.call(
            "resolve_time",
            json!({"local":"2024-03-10T02:30","time_zone":"America/New_York"})
        )
        .await["error"],
        "nonexistent_local_time"
    );
    let all_day = json!({"title":"全天","time":{"type":"all_day","start_date":"2024-11-03","end_date":"2024-11-04"}});
    m.ok(
        "event_create",
        json!({"request_id":"day","id":"day","base_version":0,"data":all_day}),
    )
    .await;
    let day=m.ok("calendar_query",json!({"start_date":"2024-11-04","end_date":"2024-11-05","time_zone":"Asia/Hong_Kong","categories":"events","q":"全天"})).await;
    assert!(day["events"].as_array().unwrap().is_empty());
    m.ok("todo_create",json!({"request_id":"todo","id":"todo","base_version":0,"data":{"title":"待办","plan":{"start_at":"2024-11-03T05:30:00.000000001Z","end_at":"2024-11-03T06:30:00.000000002Z","time_zone":"America/New_York"},"deadline":{"type":"date","date":"2024-11-04"}}})).await;
    let extra = json!({"start_at":"2024-11-04T05:30:00.000000003Z","end_at":"2024-11-04T06:30:00.000000004Z","time_zone":"America/New_York"});
    let done=m.ok("todo_update",json!({"request_id":"todo-done","id":"todo","base_version":1,"patch":{"completed":true,"completed_at":"2024-11-05T01:02:03.123456789Z","extra_plans":[extra]}})).await;
    assert_eq!(done["todo"]["deadline"]["date"], "2024-11-04");
    assert_eq!(
        done["todo"]["plan"]["start_at"],
        "2024-11-03T05:30:00.000000001Z"
    );
    m.ok(
        "todo_update",
        json!({"request_id":"todo-clear","id":"todo","base_version":2,"patch":{"deadline":null}}),
    )
    .await;
    let todo = m.ok("todo_get", json!({"id":"todo"})).await;
    assert!(todo["todo"].get("deadline").is_none());
    assert!(todo["todo"]["plan"].is_object());
    assert_eq!(todo["todo"]["extra_plans"], json!([extra]));
    assert_eq!(
        todo["todo"]["completed_at"],
        "2024-11-05T01:02:03.123456789Z"
    );
    let slots = m.ok("calendar_query", json!({"start_date":"2024-11-03","end_date":"2024-11-06","time_zone":"UTC","categories":"todo_plans"})).await;
    assert_eq!(slots["todo_plans"].as_array().unwrap().len(), 2);
    assert_eq!(slots["todo_plans"][1]["execution_plan"], extra);
    assert_eq!(slots["todo_plans"][1]["plan_index"], 1);
    assert_eq!(
        m.ok("todo_list", json!({"status":"completed"})).await["todos"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        m.call(
            "todo_delete",
            json!({"request_id":"del","id":"todo","base_version":3})
        )
        .await["error"],
        "invalid_arguments"
    );
    m.ok(
        "todo_delete",
        json!({"request_id":"todo-del","id":"todo","base_version":3,"confirm":true}),
    )
    .await;
    assert_eq!(
        m.call(
            "todo_create",
            json!({"request_id":"resurrect","id":"todo","base_version":0,"data":{"title":"no"}})
        )
        .await["error"],
        "todo_deleted"
    );
    m.ok(
        "event_delete",
        json!({"request_id":"event-del","id":"event","base_version":3,"confirm":true}),
    )
    .await;
    m.ok(
        "event_delete",
        json!({"request_id":"day-del","id":"day","base_version":1,"confirm":true}),
    )
    .await;
    assert_eq!(f.count("SELECT count(*) FROM events WHERE deleted=0"), 0);
    m.close().await;
    f.assert_no_credentials_in_logs(&m.log, &[&header, &web]);
    assert!(
        !fs::read_to_string(&m.log)
            .unwrap()
            .contains("private-body-marker")
    );
    server.stop();
}
