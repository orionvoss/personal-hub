use super::*;

#[test]
fn recurring_todo_filters_exclude_unrelated_templates_before_expansion() {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch("CREATE TABLE todo_series(id TEXT,version INTEGER,deleted INTEGER,data TEXT); CREATE TABLE todos(id TEXT,source TEXT)").unwrap();
    for index in 0..151 {
        let group = if index == 150 { "target" } else { "unrelated" };
        let data = json!({"start_date":"2026-01-01","rule":{"frequency":"daily","interval":1,"weekdays":[],"ending":{"type":"never"}},"title":group,"relations":{"parent_id":format!("{group}-parent"),"primary_project_id":format!("{group}-project"),"project_ids":[]},"ended_on":null});
        c.execute(
            "INSERT INTO todo_series VALUES(?1,1,0,?2)",
            (format!("series-{index:03}"), data.to_string()),
        )
        .unwrap();
    }
    let materialized = occurrence_id("series-150", "2026-06-15");
    c.execute(
        "INSERT INTO todos VALUES(?1,?2)",
        (
            &materialized,
            json!({"series_id":"series-150","nominal_date":"2026-06-15"}).to_string(),
        ),
    )
    .unwrap();
    for (q, project_id, parent_id) in [
        (Some("TARGET"), None, None),
        (None, Some("target-project"), None),
        (None, None, Some("target-parent")),
    ] {
        let range = Range {
            start_date: "2026-01-01".into(),
            end_date: "2027-01-01".into(),
            q: q.map(str::to_owned),
            project_id: project_id.map(str::to_owned),
            parent_id: parent_id.map(str::to_owned),
        };
        let result = occurrences(&c, &range);
        assert!(
            result.is_ok(),
            "Unrelated templates must not exhaust a filtered recurrence window"
        );
        let result = result.ok().unwrap();
        assert_eq!(result.len(), 364);
        assert!(
            result
                .iter()
                .all(|v| v["series_id"] == "series-150" && v["todo_id"] != materialized)
        );
        assert_eq!(result.first().unwrap()["nominal_date"], "2026-01-01");
        assert_eq!(result.last().unwrap()["nominal_date"], "2026-12-31");
    }
}
