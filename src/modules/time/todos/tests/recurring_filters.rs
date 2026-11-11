use super::*;

#[test]
fn filtered_recurring_lists_bound_expansion_to_visible_dates_and_states() {
    let mut c = table();
    c.execute_batch("CREATE TABLE todo_series(id TEXT,version INTEGER,deleted INTEGER,data TEXT)")
        .unwrap();
    for index in 0..30 {
        let data = json!({"start_date":"2026-01-01","rule":{"frequency":"daily","interval":1,"weekdays":[],"ending":{"type":"never"}},"title":"daily","relations":null,"ended_on":null});
        c.execute(
            "INSERT INTO todo_series VALUES(?1,1,0,?2)",
            (format!("series-{index:03}"), data.to_string()),
        )
        .unwrap();
    }
    seed(&c, "completed", None, true);
    let materialized = crate::modules::time::todo_series::occurrence_id("series-000", "2026-06-15");
    seed(
        &c,
        &materialized,
        Some(json!({"type":"date","date":"2026-06-15"})),
        false,
    );
    c.execute(
        "UPDATE todos SET source=?1 WHERE id=?2",
        (
            json!({"series_id":"series-000","nominal_date":"2026-06-15","series_version":1})
                .to_string(),
            &materialized,
        ),
    )
    .unwrap();
    let cases = [
        (
            json!({"due":"today","time_zone":"Asia/Hong_Kong"}),
            "2026-06-14T17:00:00Z",
            29,
            1,
        ),
        (json!({"status":"completed"}), "2026-06-15T12:00:00Z", 0, 1),
        (json!({"status":"skipped"}), "2026-06-15T12:00:00Z", 0, 0),
        (json!({"plan":"today"}), "2026-06-15T12:00:00Z", 0, 0),
        (json!({"due":"none"}), "2026-06-15T12:00:00Z", 0, 1),
        (json!({"due":"today"}), "2026-06-15T12:00:00Z", 29, 1),
        (json!({"due":"overdue"}), "2026-01-02T12:00:00Z", 30, 0),
        (json!({"due":"future"}), "2026-12-30T12:00:00Z", 30, 0),
        (json!({"due":"today"}), "2027-01-01T12:00:00Z", 0, 0),
        (json!({"due":"overdue"}), "2026-01-01T12:00:00Z", 0, 0),
        (json!({"due":"future"}), "2026-12-31T12:00:00Z", 0, 0),
    ];
    for (mut query, at, virtual_count, todo_count) in cases {
        query["include_recurring"] = json!(true);
        query["start_date"] = json!("2026-01-01");
        query["end_date"] = json!("2027-01-01");
        if query.get("time_zone").is_none() {
            query["time_zone"] = json!("UTC");
        }
        let tx = c.transaction().unwrap();
        let result = queries::list_at(
            &tx,
            serde_json::from_value(query.clone()).unwrap(),
            at.parse().unwrap(),
        );
        assert!(
            result.is_ok(),
            "Filtered list must not expand excluded occurrences: {query}"
        );
        let body = result.ok().unwrap().body;
        assert_eq!(
            body["occurrences"].as_array().unwrap().len(),
            virtual_count,
            "{query}"
        );
        assert_eq!(
            body["todos"].as_array().unwrap().len(),
            todo_count,
            "{query}"
        );
    }
    // Status-only callers retain the legacy shape without a clock reference.
    {
        let query = json!({"status":"completed","include_recurring":true,"start_date":"2026-01-01","end_date":"2027-01-01"});
        let tx = c.transaction().unwrap();
        let body = queries::list_at(
            &tx,
            serde_json::from_value(query).unwrap(),
            "2026-06-15T12:00:00Z".parse().unwrap(),
        )
        .ok()
        .unwrap()
        .body;
        assert_eq!(body["todos"][0]["id"], "completed");
        assert_eq!(body["occurrences"], json!([]));
        assert!(body.get("reference").is_none());
    }
    // A genuinely broad window still keeps the original response-size guard.
    {
        let query =
            json!({"include_recurring":true,"start_date":"2026-01-01","end_date":"2027-01-01"});
        let tx = c.transaction().unwrap();
        assert!(
            queries::list_at(
                &tx,
                serde_json::from_value(query).unwrap(),
                "2026-06-15T12:00:00Z".parse().unwrap()
            )
            .is_err()
        );
    }
    for (start, end) in [
        ("2026-01-01", "2027-01-03"),
        ("invalid", "2027-01-01"),
        ("2026-01-01", "2026-01-01"),
    ] {
        let query = json!({"status":"completed","include_recurring":true,"start_date":start,"end_date":end});
        let tx = c.transaction().unwrap();
        assert!(
            queries::list_at(
                &tx,
                serde_json::from_value(query).unwrap(),
                "2026-01-01T12:00:00Z".parse().unwrap()
            )
            .is_err()
        );
    }
}
