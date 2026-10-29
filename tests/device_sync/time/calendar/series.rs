use super::*;

#[test]
fn calendar_series_discovery_seek_pages_summaries_and_nominal_exception_positions() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    for id in ["a-cancelled", "b-moved", "c-outside"] {
        assert_eq!(series(&f, &s, &a, id, 1).status, 200);
    }
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/event-series/a-cancelled/instances/0",
            Some(&op("cancel", 1))
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "PUT",
            "/event-series/b-moved/instances/0",
            Some(
                &json!({"request_id":"move","base_version":1,"data":data("far away","2028-01-01")})
            )
        )
        .status,
        200
    );
    assert_eq!(call(&f,&s,&a,"PUT","/event-series/c-outside",Some(&json!({"request_id":"group","base_version":1,"data":data("future","2030-01-01"),"rule":rule(1)}))).status,200);
    assert!(ids(&query(&f, &s, &a, "").body, "events").is_empty());
    let first = call(&f, &s, &a, "GET", "/event-series?limit=2", None);
    assert_eq!(ids(&first.body, "series"), ["a-cancelled", "b-moved"]);
    assert_eq!(first.body["has_more"], true);
    assert!(first.body["series"][0].get("data").is_none());
    assert_eq!(first.body["series"][0]["exception_count"], 1);
    let next = call(
        &f,
        &s,
        &a,
        "GET",
        "/event-series?limit=2&after=b-moved",
        None,
    );
    assert_eq!(ids(&next.body, "series"), ["c-outside"]);
    assert_eq!(next.body["has_more"], false);
    let found = call(&f, &s, &a, "GET", "/event-series?q=MOVED", None);
    assert_eq!(ids(&found.body, "series"), ["b-moved"]);
    assert!(
        ids(
            &call(&f, &s, &a, "GET", "/event-series?q=far%20away", None).body,
            "series"
        )
        .is_empty()
    );
    let ex = call(&f, &s, &a, "GET", "/event-series/b-moved/exceptions", None);
    assert_eq!(ex.body["positions"][0]["nominal_date"], "2026-10-25");
    assert_eq!(
        ex.body["positions"][0]["default_time"]["start_date"],
        "2026-10-25"
    );
    assert_eq!(
        ex.body["series"]["data"]["exceptions"][0]["data"]["time"]["start_date"],
        "2028-01-01"
    );
    assert_eq!(
        call(
            &f,
            &s,
            &a,
            "DELETE",
            "/event-series/a-cancelled",
            Some(&op("delete", 2))
        )
        .status,
        200
    );
    assert!(
        !ids(
            &call(&f, &s, &a, "GET", "/event-series", None).body,
            "series"
        )
        .contains(&"a-cancelled".to_owned())
    );
    s.stop();
}
