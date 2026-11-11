use super::*;

#[test]
fn materialization_conflict_reviews_original_current_and_creation_candidates() {
    let f = Fixture::new();
    let a = f.add("A");
    let b = f.add("B");
    let mut s = Server::start(&f);
    ok(
        &f,
        &s,
        &a,
        "POST",
        "/todo-series",
        json!({"request_id":"series","id":"series","base_version":0,
        "data":{"start_date":"2026-11-10","rule":{"frequency":"daily","interval":1,"weekdays":[],"ending":{"type":"count","count":2}},"title":"original template","relations":null,"ended_on":null}}),
    );
    let path = "/todo-series/series/occurrences/2026-11-10/materialize";
    let opened = ok(
        &f,
        &s,
        &b,
        "POST",
        path,
        json!({"request_id":"open","series_version":1,"action":"open"}),
    );
    let id = opened["todo"]["id"].as_str().unwrap();
    let remote = ok(
        &f,
        &s,
        &b,
        "PUT",
        &format!("/todos/{id}/title"),
        json!({"request_id":"remote-first","base_version":1,"title":"remote at conflict"}),
    );
    let refused = call(
        &f,
        &s,
        &a,
        "POST",
        path,
        Some(
            &json!({"request_id":"complete-old","series_version":1,"action":"complete","completed_at":"2026-11-10T03:00:00Z"}),
        ),
    );
    assert_eq!(refused.status, 409);
    assert_eq!(refused.body["error"], "occurrence_already_materialized");
    let conflicts = call(&f, &s, &a, "GET", "/sync/conflicts", None);
    let conflict_id = conflicts.body["conflicts"][0]["id"].as_str().unwrap();
    ok(
        &f,
        &s,
        &b,
        "PUT",
        &format!("/todos/{id}/title"),
        json!({"request_id":"remote-later","base_version":2,"title":"newer remote title"}),
    );
    let current = ok(
        &f,
        &s,
        &b,
        "PUT",
        &format!("/todos/{id}/skip"),
        json!({"request_id":"remote-skip","base_version":3,"skipped":true}),
    );
    let high = f.count("SELECT max(sequence) FROM sync_changes");
    let detail = call(
        &f,
        &s,
        &a,
        "GET",
        &format!("/sync/conflicts/{conflict_id}"),
        None,
    );
    assert_eq!(detail.status, 200);
    let review = &detail.body["conflict"];
    assert_eq!(review["occurrence_remote"], remote["todo"]);
    assert_eq!(review["occurrence_current"], current["todo"]);
    assert_eq!(review["occurrence_local"]["id"], id);
    assert_eq!(review["occurrence_local"]["title"], "original template");
    assert_eq!(review["occurrence_local"]["completed"], true);
    assert_eq!(
        review["occurrence_local"]["completed_at"],
        "2026-11-10T03:00:00.000000000Z"
    );
    assert_eq!(
        review["occurrence_local"]["source"],
        opened["todo"]["source"]
    );
    assert_eq!(review["current"]["id"], "series");
    assert_eq!(review["current"]["version"], 1);
    assert_eq!(f.count("SELECT max(sequence) FROM sync_changes"), high);
    let actual_id = review["occurrence_current"]["id"].as_str().unwrap();
    let actual = call(&f, &s, &a, "GET", &format!("/todos/{actual_id}"), None);
    assert_eq!(actual.body["todo"], current["todo"]);
    let edited = ok(
        &f,
        &s,
        &a,
        "PUT",
        &format!("/todos/{actual_id}/title"),
        json!({"request_id":"edit-actual","base_version":4,"title":"explicit actual edit"}),
    );
    assert_eq!(edited["todo"]["source"], opened["todo"]["source"]);
    assert_eq!(edited["todo"]["skipped"], true);
    let after = call(
        &f,
        &s,
        &a,
        "GET",
        &format!("/sync/conflicts/{conflict_id}"),
        None,
    );
    assert_eq!(after.body["conflict"]["occurrence_remote"], remote["todo"]);
    assert_eq!(after.body["conflict"]["occurrence_current"], edited["todo"]);
    assert_eq!(
        after.body["conflict"]["occurrence_local"],
        review["occurrence_local"]
    );
    s.stop();
}
