use super::*;

#[test]
fn calendar_search_filters_before_limits_and_disabled_categories_skip_expansion() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    let c = f.connection();
    c.execute("WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<10002)
        INSERT INTO events SELECT printf('e-%05d',x),1,0,json_set(?1,'$.title',CASE WHEN x=10002 THEN 'last needle' ELSE 'other' END) FROM n",
        [data("other","2026-10-26").to_string()]).unwrap();
    assert_eq!(query(&f, &s, &a, "").status, 400);
    let r = query(&f, &s, &a, "&q=needle");
    assert_eq!(r.status, 200);
    assert_eq!(ids(&r.body, "events"), ["e-10002"]);
    c.execute("WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<10002)
        INSERT INTO todos(id,version,deleted,title,completed,deadline,plan) SELECT printf('t-%05d',x),1,0,
        CASE WHEN x=10002 THEN 'last needle' ELSE 'other' END,0,?1,?2 FROM n",
        (json!({"type":"date","date":"2026-10-26"}).to_string(),
        json!({"start_at":"2026-10-26T01:00:00.000000000Z","end_at":"2026-10-26T02:00:00.000000000Z","time_zone":"UTC"}).to_string())).unwrap();
    for category in ["todo_plans", "todo_deadlines"] {
        assert_eq!(
            query(&f, &s, &a, &format!("&categories={category}")).status,
            400
        );
        let r = query(&f, &s, &a, &format!("&categories={category}&q=needle"));
        assert_eq!(r.status, 200);
        assert_eq!(
            ids(
                &r.body,
                if category == "todo_plans" {
                    "todo_plans"
                } else {
                    "todos"
                }
            ),
            ["t-10002"]
        );
    }
    c.execute(
        "WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<1001)
        INSERT INTO calendar_series SELECT printf('s-%04d',x),1,0,?1 FROM n",
        [json!({"event":data("none","2026-10-26"),"rule":rule(3),"exceptions":[]}).to_string()],
    )
    .unwrap();
    assert_eq!(query(&f, &s, &a, "&categories=none").status, 200);
    assert_eq!(
        query(&f, &s, &a, "&categories=todo_plans&q=needle").status,
        200
    );
    assert_eq!(
        query(&f, &s, &a, "&categories=events&q=impossible").body["error"],
        "recurrence_query_limit"
    );
    s.stop();
}
#[test]
fn calendar_filtered_total_limit_and_recurrence_work_budget_fail_whole_query() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    let c = f.connection();
    c.execute("WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<5001)
        INSERT INTO todos(id,version,deleted,title,completed,deadline,plan) SELECT printf('t-%05d',x),1,0,'needle',0,?1,?2 FROM n",
        (json!({"type":"date","date":"2026-10-26"}).to_string(),
        json!({"start_at":"2026-10-26T01:00:00.000000000Z","end_at":"2026-10-26T02:00:00.000000000Z","time_zone":"UTC"}).to_string())).unwrap();
    assert_eq!(
        query(&f, &s, &a, "&q=needle").body["error"],
        "calendar_query_limit"
    );
    assert_eq!(
        query(&f, &s, &a, "&categories=todo_plans&q=needle").status,
        200
    );
    c.execute(
        "WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<150)
        INSERT INTO calendar_series SELECT printf('s-%04d',x),1,0,?1 FROM n",
        [
            json!({"event":data("none","2026-01-01"),"rule":rule(1000),"exceptions":[]})
                .to_string(),
        ],
    )
    .unwrap();
    let r = call(
        &f,
        &s,
        &a,
        "GET",
        "/events?start_date=2026-01-01&end_date=2027-01-01&time_zone=UTC&q=not-present",
        None,
    );
    assert_eq!(r.body["error"], "recurrence_query_limit");
    s.stop();
}
