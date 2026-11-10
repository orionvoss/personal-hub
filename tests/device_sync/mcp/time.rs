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
    let done=m.ok("todo_update",json!({"request_id":"todo-done","id":"todo","base_version":1,"patch":{"completed":true}})).await;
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_projects_subtasks_and_project_conflict_use_formal_authority() {
    let f = Fixture::new();
    let header = f.add("mcp");
    let web = f.add("web");
    let mut server = Server::start(&f);
    let config = mcp_config(&f, &server.address, &header, "projects", true);
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    m.baseline().await;
    m.ok("project_create",json!({"request_id":"p","id":"p","base_version":0,"data":{"title":"project","kind":"project"}})).await;
    m.ok("project_create",json!({"request_id":"q","id":"q","base_version":0,"data":{"title":"period","kind":"period","parent_id":"p","end_date":"2026-12-31"}})).await;
    let relation = json!({"parent_id":null,"primary_project_id":"p","project_ids":["q"]});
    m.ok("todo_create",json!({"request_id":"task","id":"task","base_version":0,"data":{"title":"task","relations":relation}})).await;
    m.ok("todo_create",json!({"request_id":"sub","id":"sub","base_version":0,"data":{"title":"sub","relations":{"parent_id":"task","primary_project_id":null,"project_ids":[]}}})).await;
    let done = m
        .ok(
            "todo_update",
            json!({"request_id":"done","id":"task","base_version":1,"patch":{"completed":true}}),
        )
        .await;
    assert_eq!(done["todo"]["relations"], relation);
    assert_eq!(
        m.ok("todo_get", json!({"id":"sub"})).await["todo"]["completed"],
        false
    );
    assert_eq!(
        m.ok("todo_list", json!({"project_id":"q"})).await["todos"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        m.ok("todo_list", json!({"parent_id":"task"})).await["todos"][0]["id"],
        "sub"
    );
    assert_eq!(
        m.ok("project_list", json!({})).await["projects"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let p = m.ok("project_get", json!({"id":"p"})).await["project"].clone();
    let mut data = p["data"].clone();
    data["description"] = json!("remote");
    assert_eq!(
        call(
            &f,
            &server,
            &web,
            "PUT",
            "/projects/p",
            Some(&json!({"request_id":"remote","base_version":1,"data":data}))
        )
        .status,
        200
    );
    assert_eq!(
        m.call(
            "project_update",
            json!({"request_id":"stale","id":"p","base_version":1,"patch":{"title":"local"}})
        )
        .await["error"],
        "version_conflict"
    );
    let list = m.ok("conflict_list", json!({})).await;
    let id = &list["conflicts"][0]["id"];
    let candidate = m.ok("conflict_get", json!({"id":id})).await;
    assert_eq!(candidate["conflict"]["local"]["data"]["title"], "local");
    m.ok("conflict_decide",json!({"request_id":"choose","id":id,"expected_version":2,"choice":"use_local","confirm":true})).await;
    m.ok(
        "conflict_apply",
        json!({"request_id":"apply","id":id,"decision_id":"choose","confirm":true}),
    )
    .await;
    assert_eq!(
        m.ok("project_get", json!({"id":"p"})).await["project"]["data"]["title"],
        "local"
    );
    let baseline = m.ok("baseline_sync", json!({"page_size":1})).await;
    assert_eq!(baseline["links_complete"], true);
    m.ok(
        "todo_update",
        json!({"request_id":"detach","id":"sub","base_version":1,"patch":{"relations":null}}),
    )
    .await;
    m.ok(
        "todo_delete",
        json!({"request_id":"delete-task","id":"task","base_version":2,"confirm":true}),
    )
    .await;
    m.ok("project_update",json!({"request_id":"move","id":"q","base_version":1,"patch":{"parent_id":null,"start_date":"2026-01-01"}})).await;
    m.ok(
        "project_delete",
        json!({"request_id":"delete-p","id":"p","base_version":3,"confirm":true}),
    )
    .await;
    let artifact = f.directory.path().join("mcp-projects");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    m.close().await;
    server.stop();
}
