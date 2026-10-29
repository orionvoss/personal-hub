use super::*;

#[test]
fn calendar_range_overlap_half_open_order_timezone_year_leap_and_nanosecond_boundaries() {
    let f = Fixture::new();
    let a = f.add("A");
    let mut s = Server::start(&f);
    for (id, time) in [
        ("all", all_day("2026-10-23", "2026-10-26")),
        (
            "prior",
            timed(
                "2026-10-23T23:00:00+08:00",
                "2026-10-24T01:00:00+08:00",
                "Asia/Hong_Kong",
            ),
        ),
        (
            "covers",
            timed("2026-10-01T00:00:00Z", "2026-11-01T00:00:00Z", "UTC"),
        ),
        (
            "overlap-a",
            timed(
                "2026-10-24T10:00:00+08:00",
                "2026-10-24T11:00:00+08:00",
                "Asia/Hong_Kong",
            ),
        ),
        (
            "overlap-b",
            timed(
                "2026-10-24T10:00:00+08:00",
                "2026-10-24T12:00:00+08:00",
                "Asia/Hong_Kong",
            ),
        ),
        (
            "end-boundary",
            timed(
                "2026-10-23T10:00:00+08:00",
                "2026-10-24T00:00:00+08:00",
                "Asia/Hong_Kong",
            ),
        ),
        (
            "start-boundary",
            timed(
                "2026-10-25T00:00:00+08:00",
                "2026-10-25T01:00:00+08:00",
                "Asia/Hong_Kong",
            ),
        ),
        (
            "nano",
            timed(
                "2026-10-23T23:00:00+08:00",
                "2026-10-24T00:00:00.000000001+08:00",
                "Asia/Hong_Kong",
            ),
        ),
        ("year", all_day("2026-12-31", "2027-01-03")),
        ("leap", all_day("2024-02-29", "2024-03-02")),
    ] {
        assert_eq!(post(&f, &s, &a, &create(id, id, data(time))).status, 200);
    }
    let r = query(&f, &s, &a, "2026-10-24", "2026-10-25", "Asia/Hong_Kong");
    assert_eq!(r.status, 200);
    assert!(ids(&r) == vec!["all", "covers", "nano", "prior", "overlap-a", "overlap-b"]);
    assert!(query(&f, &s, &a, "2026-10-24", "2026-10-25", "Asia/Hong_Kong").body == r.body);
    let utc = query(&f, &s, &a, "2026-10-24", "2026-10-25", "UTC");
    assert!(ids(&utc) == vec!["all", "covers", "overlap-a", "overlap-b", "start-boundary"]);
    for zone in [
        "UTC",
        "Asia/Hong_Kong",
        "America/New_York",
        "Pacific/Auckland",
    ] {
        assert!(ids(&query(&f, &s, &a, "2027-01-01", "2027-01-02", zone)) == vec!["year"]);
        assert!(ids(&query(&f, &s, &a, "2024-02-29", "2024-03-01", zone)) == vec!["leap"]);
    }
    assert!(ids(&query(&f, &s, &a, "2027-01-03", "2027-01-04", "UTC")).is_empty());
    assert_eq!(
        query(&f, &s, &a, "2024-01-01", "2025-01-01", "UTC").status,
        200
    );
    for (start, end, zone) in [
        ("2026-02-29", "2026-03-02", "UTC"),
        ("2026-10-24", "2026-10-24", "UTC"),
        ("2026-10-25", "2026-10-24", "UTC"),
        ("2024-01-01", "2025-01-02", "UTC"),
        ("2026-10-24", "2026-10-25", "Unknown/Zone"),
        ("2011-12-30", "2011-12-31", "Pacific/Apia"),
    ] {
        assert_eq!(query(&f, &s, &a, start, end, zone).status, 400);
    }
    for path in [
        "/events",
        "/events?start_date=2026-10-24&start_date=2026-10-25&end_date=2026-10-26&time_zone=UTC",
        "/events?start_date=2026-10-24&end_date=2026-10-26&time_zone=UTC&limit=1",
    ] {
        assert_eq!(call(&f, &s, &a, "GET", path, None).status, 400);
    }
    // A DST day is 23/25 hours; explicit offsets remain distinct time points.
    let gap = call(
        &f,
        &s,
        &a,
        "POST",
        "/calendar/resolve-time",
        Some(&json!({"local":"2026-03-08T02:30","time_zone":"America/New_York"})),
    );
    assert_eq!(gap.body["error"], "nonexistent_local_time");
    let fold = call(
        &f,
        &s,
        &a,
        "POST",
        "/calendar/resolve-time",
        Some(&json!({"local":"2026-11-01T01:30","time_zone":"America/New_York"})),
    );
    assert_eq!(fold.status, 200);
    assert_eq!(fold.body["candidates"].as_array().unwrap().len(), 2);
    let time = timed(
        fold.body["candidates"][0]["instant"].as_str().unwrap(),
        fold.body["candidates"][1]["instant"].as_str().unwrap(),
        "America/New_York",
    );
    assert_eq!(
        post(&f, &s, &a, &create("fold", "fold", data(time))).status,
        200
    );
    assert!(
        ids(&query(
            &f,
            &s,
            &a,
            "2026-11-01",
            "2026-11-02",
            "America/New_York"
        )) == vec!["fold"]
    );
    s.stop();
}
