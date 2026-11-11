use super::*;

#[test]
fn reconciliation_text_appends_true_conflict_delete_edit_and_missing_base_never_choose_a_winner() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    assert_eq!(
        push(&f, &s, &a, &put("seed", "note", 0, "共同文本\n")).status,
        200
    );
    assert_eq!(
        push(
            &f,
            &s,
            &b,
            &put("remote-append", "note", 1, "共同文本\n远端追加\n")
        )
        .status,
        200
    );
    assert_eq!(
        push(
            &f,
            &s,
            &a,
            &put("local-append", "note", 1, "共同文本\n本地追加\n")
        )
        .status,
        409
    );
    let id = conflict_id(&f, &s, &a, "local-append");
    let c = call(&f, &s, &a, "GET", &format!("/sync/conflicts/{id}"), None);
    assert_eq!(
        c.body["conflict"]["local"]["content"],
        "共同文本\n本地追加\n"
    );
    assert_eq!(
        c.body["conflict"]["remote"]["content"],
        "共同文本\n远端追加\n"
    );
    assert_eq!(
        f.count("SELECT version FROM sync_records WHERE id='note'"),
        2
    );
    assert_eq!(push(&f, &s, &b, &delete("delete", "note", 2)).status, 200);
    assert_eq!(
        push(
            &f,
            &s,
            &a,
            &put("offline-edit", "note", 2, "保留这段离线内容")
        )
        .status,
        409
    );
    let id = conflict_id(&f, &s, &a, "offline-edit");
    let decision = json!({"decision_id":"new-record","expected_version":3,"action":"recreate","confirm":true,"command":put("new-record","retained-note",0,"保留这段离线内容")});
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            &format!("/sync/conflicts/{id}/decision"),
            Some(&decision)
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "POST",
            &format!("/sync/conflicts/{id}/apply"),
            Some(&json!({"decision_id":"new-record"}))
        )
        .status,
        200
    );
    assert_eq!(
        f.count("SELECT deleted FROM sync_records WHERE id='note'"),
        1
    );
    assert_eq!(
        f.count("SELECT count(*) FROM sync_records WHERE id='retained-note' AND deleted=0"),
        1
    );
    assert_eq!(
        push(&f, &s, &a, &put("guess", "retained-note", 999, "guess")).status,
        409
    );
    let missing = conflict_id(&f, &s, &a, "guess");
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "GET",
            &format!("/sync/conflicts/{missing}"),
            None
        )
        .body["conflict"]["base_available"],
        false
    );
    assert_eq!(call(&f,&s,&a,"POST",&format!("/sync/conflicts/{missing}/decision"),Some(&json!({"decision_id":"no-guess","expected_version":1,"action":"submit","command":put("no-guess","retained-note",1,"guess"),"confirm":true}))).body["error"],"common_base_unavailable");
    let backup = f.directory.path().join("notes");
    backup_ok(&f, "create", &f.db, Some(&backup));
    backup_ok(&f, "check", &backup, None);
    s.stop();
}
