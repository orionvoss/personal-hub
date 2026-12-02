use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_sdk_time_lifecycle_execution_and_recurrence() {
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
    let changed = m.ok("event_update", json!({"request_id":"event-update","id":"event","base_version":1,"patch":{"title":"new","location":null}})).await;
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
    let conflict = m.call("event_update", json!({"request_id":"stale","id":"event","base_version":2,"patch":{"title":"must not overwrite"}})).await;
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
    let day = m.ok("calendar_query", json!({"start_date":"2024-11-04","end_date":"2024-11-05","time_zone":"Asia/Hong_Kong","categories":"events","q":"全天"})).await;
    assert!(day["events"].as_array().unwrap().is_empty());
    m.ok("todo_create", json!({"request_id":"todo","id":"todo","base_version":0,"data":{"title":"待办","plan":{"start_at":"2024-11-03T05:30:00.000000001Z","end_at":"2024-11-03T06:30:00.000000002Z","time_zone":"America/New_York"},"deadline":{"type":"date","date":"2024-11-04"}}})).await;
    let extra = json!({"start_at":"2024-11-04T05:30:00.000000003Z","end_at":"2024-11-04T06:30:00.000000004Z","time_zone":"America/New_York"});
    let done = m.ok("todo_update", json!({"request_id":"todo-done","id":"todo","base_version":1,"patch":{"completed":true,"completed_at":"2024-11-05T01:02:03.123456789Z","extra_plans":[extra]}})).await;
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

    let exec_original = m
        .ok(
            "todo_create",
            json!({"request_id":"exec-seed","id":"exec-task","base_version":0,"data":{"title":"task"}}),
        )
        .await;
    let plan = json!({"start_at":"2026-11-10T01:00:00.000000001Z","end_at":"2026-11-10T02:00:00.000000002Z","time_zone":"UTC"});
    let exec_extra = json!({"start_at":"2026-11-11T03:00:00.000000003Z","end_at":"2026-11-11T04:00:00.000000004Z","time_zone":"UTC"});
    let completed_at = "2026-11-12T05:06:07.123456789Z";
    for (req, patch, error) in [
        (
            "exec-missing-plan",
            json!({"extra_plans":[exec_extra]}),
            "invalid_todo_plans",
        ),
        (
            "exec-not-completed",
            json!({"completed_at":completed_at}),
            "invalid_completion_time",
        ),
    ] {
        let failed = m
            .call(
                "todo_update",
                json!({"request_id":req,"id":"exec-task","base_version":1,"patch":patch}),
            )
            .await;
        assert_eq!(failed["outcome"], "failed");
        assert_eq!(failed["error"], error);
        assert_eq!(failed["data"]["http_status"], 400);
        assert_eq!(
            call(&f, &server, &web, "GET", "/todos/exec-task", None).body["todo"],
            exec_original["todo"]
        );
    }
    let exec_done = m.ok("todo_update", json!({"request_id":"exec-done","id":"exec-task","base_version":1,"patch":{"completed":true,"completed_at":completed_at,"plan":plan,"extra_plans":[exec_extra],"deadline":{"type":"date","date":"2026-11-12"}}})).await;
    assert_eq!(
        call(
            &f,
            &server,
            &web,
            "DELETE",
            "/todos/exec-task",
            Some(&json!({"request_id":"exec-remote-delete","base_version":2}))
        )
        .status,
        200
    );
    let exec_conflict = m.call("todo_update", json!({"request_id":"exec-local-edit","id":"exec-task","base_version":2,"patch":{"title":"completed local candidate"}})).await;
    assert_eq!(exec_conflict["error"], "todo_deleted");
    let conflicts = m.ok("conflict_list", json!({})).await;
    let cid = conflicts["conflicts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["entity_id"] == "exec-task")
        .unwrap()["id"]
        .clone();
    let review = m.ok("conflict_get", json!({"id":cid})).await;
    assert_eq!(review["conflict"]["base"], exec_done["todo"]);
    assert_eq!(review["conflict"]["current"]["deleted"], true);
    m.ok("conflict_decide", json!({"request_id":"exec-recreate","id":cid,"expected_version":3,"choice":"recreate_local","new_id":"exec-recreated","confirm":true})).await;
    m.ok(
        "conflict_apply",
        json!({"request_id":"exec-apply","id":cid,"decision_id":"exec-recreate","confirm":true}),
    )
    .await;
    let mut expected = exec_done["todo"].clone();
    expected["id"] = json!("exec-recreated");
    expected["version"] = json!(1);
    expected["title"] = json!("completed local candidate");
    assert_eq!(
        m.ok("todo_get", json!({"id":"exec-recreated"})).await["todo"],
        expected
    );
    assert_eq!(
        call(&f, &server, &web, "GET", "/todos/exec-recreated", None).body["todo"],
        expected
    );
    assert_eq!(
        f.count("SELECT count(*) FROM todos WHERE id='exec-task' AND deleted=1 AND version=3"),
        1
    );
    assert_eq!(
        m.ok("conflict_get", json!({"id":cid})).await["conflict"]["resolved"],
        true
    );

    m.ok("series_create", json!({"request_id":"series","id":"series","base_version":0,"data":event("系列"),"rule":rule()})).await;
    assert_eq!(
        m.ok("series_get", json!({"id":"series"})).await["series"]["version"],
        1
    );
    let list = m.ok("series_list", json!({"limit":1})).await;
    assert_eq!(list["series"].as_array().unwrap().len(), 1);
    assert_eq!(m.call("series_update", json!({"request_id":"missing-scope","id":"series","base_version":1,"patch":{"event":{"title":"no"}}})).await["error"], "invalid_arguments");
    m.ok("series_instance_update", json!({"request_id":"once","id":"series","base_version":1,"scope":"instance","position":0,"patch":{"title":"仅这次"}})).await;
    let once = m
        .ok("series_instance_get", json!({"id":"series","position":0}))
        .await;
    assert_eq!(once["instance"]["id"], "s:series:0");
    assert_eq!(once["instance"]["data"]["title"], "仅这次");
    m.ok("series_update", json!({"request_id":"whole","id":"series","base_version":2,"scope":"series","patch":{"event":{"title":"整组新标题"}}})).await;
    assert_eq!(
        m.ok("series_instance_get", json!({"id":"series","position":0}))
            .await["instance"]["data"]["title"],
        "仅这次"
    );
    let mut new_rule = rule();
    new_rule["frequency"] = json!("yearly");
    let locked = m.call("series_update", json!({"request_id":"locked","id":"series","base_version":3,"scope":"series","patch":{"rule":new_rule}})).await;
    assert_eq!(locked["outcome"], "failed");
    assert_eq!(locked["error"], "series_schedule_locked");
    m.ok("series_instance_cancel", json!({"request_id":"cancel","id":"series","base_version":3,"scope":"instance","position":1,"confirm":true})).await;
    assert_eq!(
        m.ok("series_exceptions", json!({"id":"series"})).await["series"]["data"]["exceptions"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    m.ok("series_instance_restore", json!({"request_id":"restore","id":"series","base_version":4,"scope":"instance","position":0,"confirm":true})).await;
    assert_eq!(
        m.ok("series_instance_get", json!({"id":"series","position":0}))
            .await["instance"]["data"]["title"],
        "整组新标题"
    );
    m.ok("series_delete", json!({"request_id":"delete","id":"series","base_version":5,"scope":"series","confirm":true})).await;
    assert_eq!(m.call("series_instance_restore", json!({"request_id":"no-revive","id":"series","base_version":6,"scope":"instance","position":1,"confirm":true})).await["error"], "series_deleted");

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
async fn mcp_sdk_time_projects_subtasks_and_recurring_todos() {
    let f = Fixture::new();
    let header = f.add("mcp");
    let web = f.add("web");
    let mut server = Server::start(&f);
    let config = mcp_config(&f, &server.address, &header, "projects", true);
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    m.baseline().await;

    m.ok("project_create", json!({"request_id":"p","id":"p","base_version":0,"data":{"title":"project","kind":"project"}})).await;
    m.ok("project_create", json!({"request_id":"q","id":"q","base_version":0,"data":{"title":"period","kind":"period","parent_id":"p","end_date":"2026-12-31"}})).await;
    let relation = json!({"parent_id":null,"primary_project_id":"p","project_ids":["q"]});
    m.ok("todo_create", json!({"request_id":"task","id":"task","base_version":0,"data":{"title":"task","relations":relation}})).await;
    m.ok("todo_create", json!({"request_id":"sub","id":"sub","base_version":0,"data":{"title":"sub","relations":{"parent_id":"task","primary_project_id":null,"project_ids":[]}}})).await;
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
    let pid = &list["conflicts"][0]["id"];
    let candidate = m.ok("conflict_get", json!({"id":pid})).await;
    assert_eq!(candidate["conflict"]["local"]["data"]["title"], "local");
    m.ok("conflict_decide", json!({"request_id":"choose","id":pid,"expected_version":2,"choice":"use_local","confirm":true})).await;
    m.ok(
        "conflict_apply",
        json!({"request_id":"apply","id":pid,"decision_id":"choose","confirm":true}),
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
    m.ok("project_update", json!({"request_id":"move","id":"q","base_version":1,"patch":{"parent_id":null,"start_date":"2026-01-01"}})).await;
    m.ok(
        "project_delete",
        json!({"request_id":"delete-p","id":"p","base_version":3,"confirm":true}),
    )
    .await;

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
    let opened = m.ok("todo_series_materialize", json!({"request_id":"repeat-open","id":"repeat","base_version":1,"date":"2026-02-28","action":"open"})).await;
    assert_eq!(opened["existing"], true);
    assert!(opened["sequence"].is_null());
    m.ok("todo_skip", json!({"request_id":"repeat-restore","id":id,"base_version":1,"skipped":false,"confirm":true})).await;
    let ts_done = m.ok("todo_update", json!({"request_id":"repeat-done","id":id,"base_version":2,"patch":{"completed":true,"completed_at":"2026-02-28T10:00:00.123456789Z"}})).await;
    assert_eq!(ts_done["todo"]["source"], skipped["todo"]["source"]);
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
    assert_eq!(m.call("todo_series_update", json!({"request_id":"repeat-stale","id":"repeat","base_version":1,"patch":{"title":"本地标题"}})).await["error"], "version_conflict");
    let conflicts = m.ok("conflict_list", json!({})).await;
    let conflict_id = conflicts["conflicts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["entity_id"] == "repeat" && c["resolved"] == false)
        .unwrap()["id"]
        .as_str()
        .unwrap();
    let details = m.ok("conflict_get", json!({"id":conflict_id})).await;
    assert_eq!(details["conflict"]["base"]["data"]["title"], "月末核对");
    assert_eq!(details["conflict"]["local"]["data"]["title"], "本地标题");
    m.ok("conflict_decide", json!({"request_id":"repeat-decision","id":conflict_id,"expected_version":2,"choice":"use_local","confirm":true})).await;
    m.ok("conflict_apply", json!({"request_id":"repeat-apply","id":conflict_id,"decision_id":"repeat-decision","confirm":true})).await;
    let current = m.ok("todo_series_get", json!({"id":"repeat"})).await;
    assert_eq!(current["todo_series"]["data"]["title"], "本地标题");
    let calendar = m
        .ok(
            "calendar_query",
            json!({"start_date":"2026-03-01","end_date":"2026-04-01","time_zone":"UTC"}),
        )
        .await;
    assert_eq!(calendar["todo_occurrences"][0]["title"], "本地标题");
    m.ok("todo_series_end", json!({"request_id":"repeat-end","id":"repeat","base_version":3,"date":"2026-02-28","confirm":true})).await;
    let remaining = m
        .ok(
            "todo_series_occurrences",
            json!({"start_date":"2026-03-01","end_date":"2026-04-01"}),
        )
        .await;
    assert!(remaining["occurrences"].as_array().unwrap().is_empty());
    m.baseline().await;
    let saved = m.ok("todo_get", json!({"id":id})).await;
    assert_eq!(saved["todo"], ts_done["todo"]);
    m.ok("todo_update", json!({"request_id":"reopen-for-conflict","id":id,"base_version":3,"patch":{"completed":false}})).await;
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
    assert_eq!(m.call("todo_update", json!({"request_id":"local-title","id":id,"base_version":4,"patch":{"title":"保留本地未跳过候选"}})).await["error"], "version_conflict");
    let conflicts = m.ok("conflict_list", json!({})).await;
    let conflict_id = conflicts["conflicts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["entity_id"] == id && c["resolved"] == false)
        .unwrap()["id"]
        .as_str()
        .unwrap();
    m.ok("conflict_decide", json!({"request_id":"skip-choice","id":conflict_id,"expected_version":5,"choice":"use_local","confirm":true})).await;
    m.ok("conflict_apply", json!({"request_id":"skip-apply","id":conflict_id,"decision_id":"skip-choice","confirm":true})).await;
    let resolved = m.ok("todo_get", json!({"id":id})).await;
    assert_eq!(resolved["todo"]["title"], "保留本地未跳过候选");
    assert_eq!(resolved["todo"]["completed"], false);
    assert!(resolved["todo"].get("skipped").is_none());
    assert_eq!(resolved["todo"]["source"], skipped["todo"]["source"]);

    m.close().await;
    server.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn recurrence_interval_write_limits_preserve_legacy_series_and_receipts() {
    let f = Fixture::new();
    let writer = f.add("legacy-writer");
    let adapter = f.add("interval-mcp");
    let mut server = Server::start(&f);
    let config = mcp_config(&f, &server.address, &adapter, "intervals", true);
    let mut m = Mcp::start(&f, &config, ProtocolVersion::V_2025_11_25).await;
    m.baseline().await;

    for (kind, path, tool, table) in [
        ("series", "/event-series", "series", "calendar_series"),
        ("todo_series", "/todo-series", "todo_series", "todo_series"),
    ] {
        let rule = |interval| json!({"frequency":"daily","interval":interval,"weekdays":[],"ending":{"type":"count","count":20}});
        let create = |id: &str, interval| {
            let mut body = json!({"request_id":id,"id":id,"base_version":0});
            if kind == "series" {
                body["data"] = json!({"title":id,"description":null,"location":null,"time":{"type":"all_day","start_date":"2026-11-01","end_date":"2026-11-02"}});
                body["rule"] = rule(interval);
            } else {
                body["data"] = json!({"title":id,"start_date":"2026-11-01","rule":rule(interval),"relations":null,"ended_on":null});
            }
            body
        };
        for interval in [1, 11, 12] {
            let id = format!("{tool}-{interval}");
            let body = create(&id, interval);
            let response = call(&f, &server, &writer, "POST", path, Some(&body));
            assert_eq!(response.status, if interval == 12 { 400 } else { 200 });
            if interval == 12 {
                assert_eq!(response.body["error"], "invalid_recurrence_interval");
            }
            let mcp_id = format!("mcp-{id}");
            let args = create(&mcp_id, interval);
            let response = m.call(&format!("{tool}_create"), args.clone()).await;
            if interval == 12 {
                assert_eq!(response["error"], "invalid_arguments");
            } else {
                assert_eq!(response["outcome"], "confirmed");
                let mut update =
                    json!({"request_id":format!("failed-{mcp_id}"),"id":mcp_id,"base_version":1});
                if kind == "series" {
                    update["scope"] = json!("series");
                }
                update["patch"] = json!({"rule":rule(12)});
                assert_eq!(
                    m.call(&format!("{tool}_update"), update).await["error"],
                    "invalid_recurrence_interval"
                );
            }
        }

        let id = format!("legacy-{tool}");
        let target = format!("{path}/{id}");
        let accepted = create(&id, 1);
        assert_eq!(
            call(&f, &server, &writer, "POST", path, Some(&accepted)).status,
            200
        );
        // Reproduce a confirmed old write in the isolated database, including its exact receipt.
        let interval_path = if kind == "series" {
            "$.operation.rule.interval"
        } else {
            "$.operation.data.rule.interval"
        };
        f.connection().execute_batch(&format!(
            "UPDATE {table} SET data=json_set(data,'$.rule.interval',12) WHERE id='{id}';
             UPDATE sync_changes SET {kind}_data=json_set({kind}_data,'$.rule.interval',12) WHERE {kind}_id='{id}';
             UPDATE {kind}_requests SET request_json=json_set(request_json,'{interval_path}',12),
                 response_json=json_set(response_json,'$.{kind}.data.rule.interval',12) WHERE request_id='{id}';"
        )).unwrap();
        let replay = call(&f, &server, &writer, "POST", path, Some(&create(&id, 12)));
        assert_eq!(replay.status, 200, "{}", replay.body);
        assert_eq!(replay.body[kind]["version"], 1);
        assert_eq!(replay.body[kind]["data"]["rule"]["interval"], 12);
        if kind == "series" {
            let occurrence = call(
                &f,
                &server,
                &writer,
                "GET",
                &format!("{target}/instances/1"),
                None,
            );
            assert_eq!(occurrence.body["instance"]["nominal_date"], "2026-11-13");
        } else {
            let occurrence = call(
                &f,
                &server,
                &writer,
                "GET",
                "/todo-series/occurrences?start_date=2026-11-13&end_date=2026-11-14",
                None,
            );
            assert!(
                occurrence.body["occurrences"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|item| item["series_id"] == id)
            );
        }

        let mut edit = json!({"request_id":format!("edit-{id}"),"id":id,"base_version":1});
        if kind == "series" {
            edit["scope"] = json!("series");
            edit["patch"] = json!({"event":{"title":"saved legacy event"},"rule":rule(12)});
        } else {
            edit["patch"] = json!({"title":"saved legacy todo"});
        }
        let updated = m.ok(&format!("{tool}_update"), edit.clone()).await;
        assert_eq!(updated[kind]["version"], 2);
        assert_eq!(updated[kind]["data"]["rule"]["interval"], 12);
        assert_eq!(m.ok(&format!("{tool}_update"), edit).await, updated);
    }
    m.close().await;
    server.stop();
    let artifact = f.directory.path().join("legacy-intervals");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    let restored = restore_fixture(&artifact, "restored");
    assert_eq!(
        restored.count(
            "SELECT count(*) FROM calendar_series WHERE json_extract(data,'$.rule.interval')=12"
        ),
        1
    );
    assert_eq!(
        restored.count(
            "SELECT count(*) FROM todo_series WHERE json_extract(data,'$.rule.interval')=12"
        ),
        1
    );
}
