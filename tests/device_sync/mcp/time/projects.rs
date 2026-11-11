use super::*;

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
