use super::*;

#[test]
fn module_sync_restored_server_requires_new_identity_generation_and_local_baseline() {
    let f = Fixture::new();
    let key = owner_key(&f, "init");
    let mut s = Server::start(&f);
    let writer = program_header(&f, &key_login(&f, &s, &key, None, true));
    todo(&f, &s, &writer, "retained-task");
    note(&f, &s, &writer, "private-note", "material-private-content");
    let login = module_login(&f, &s, &key, "time", None);
    let mut original = ModuleReplica::open(&f, &s, module_header(&f, &login), "time");
    original.sync(&f, &s, 1);
    let local_bytes = fs::read(&original.path).unwrap();
    let old_generation = f.generation();
    let artifact = f.directory.path().join("module-backup");
    backup_ok(&f, "create", &f.db, Some(&artifact));
    backup_ok(&f, "check", &artifact, None);
    let restored = restore_fixture(&artifact, "restored");
    let mut second = Server::start(&restored);
    assert_ne!(restored.generation(), old_generation);
    assert_eq!(original.page(&restored, &second, 200).status, 401);
    let old_client = module_login(
        &restored,
        &second,
        &key,
        "time",
        Some(login.body["client"].clone()),
    );
    assert_eq!(old_client.status, 409);
    assert_eq!(old_client.body["error"], "client_context_unavailable");
    let new_login = module_login(&restored, &second, &key, "time", None);
    let new_header = module_header(&restored, &new_login);
    assert_ne!(new_login.body["client"]["id"], login.body["client"]["id"]);
    let stale = request_text_generation(
        &restored,
        &second.address,
        Some(&new_header),
        "GET",
        "/sync/modules/time/changes?after=0&limit=200",
        None,
        Some(&old_generation),
    );
    assert_eq!(stale.status, 409);
    assert_eq!(stale.body["error"], "sync_generation_mismatch");
    let mut current = ModuleReplica::open(&restored, &second, new_header, "time");
    let write = json!({"request_id":"after-restore","id":"after-restore","base_version":0,"title":"Explicit post-recovery write"});
    let blocked = current.request(&restored, &second, "POST", "/todos", Some(&write));
    assert_eq!(blocked.status, 409);
    assert_eq!(blocked.body["error"], "baseline_required");
    current.sync(&restored, &second, 1);
    assert_eq!(current.records().len(), 1);
    assert!(current.records().contains_key("todo:retained-task"));
    assert!(
        !fs::read_to_string(&current.path)
            .unwrap()
            .contains("material-private-content")
    );
    assert_eq!(
        current
            .request(&restored, &second, "POST", "/todos", Some(&write))
            .status,
        200
    );
    assert_eq!(
        fs::read(&original.path).unwrap(),
        local_bytes,
        "old client state is not rebound to the new generation"
    );
    second.stop();
    s.stop();
}
