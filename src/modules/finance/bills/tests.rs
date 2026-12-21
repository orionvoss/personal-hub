use super::http::{PROJECTIONS, Periods, get, periods, projection};
use super::*;
use crate::core::dates;
use crate::modules::finance::{
    Data, Kind,
    money::Money,
    queries as finance,
    storage::{COLUMNS, row, storage_data},
};
use chrono::Datelike;
use rusqlite::{Connection, params};
use serde_json::{Value, json};

fn terms(day: u32) -> Terms {
    Terms {
        name: "monthly".into(),
        day,
        kind: Kind::Expense,
        currency: "CNY".into(),
        endpoint: "cny".into(),
        amount: Money(1),
        category: String::new(),
        note: String::new(),
        included_in_budget: true,
    }
}
#[test]
fn monthly_anchors_cover_29_30_31_leap_centuries_and_cross_year() {
    for (month, day, expected) in [
        ("2024-02", 29, "2024-02-29"),
        ("2025-02", 29, "2025-02-28"),
        ("2024-02", 30, "2024-02-29"),
        ("2025-02", 31, "2025-02-28"),
        ("2025-03", 31, "2025-03-31"),
        ("2000-02", 31, "2000-02-29"),
        ("2100-02", 31, "2100-02-28"),
        ("2026-12", 31, "2026-12-31"),
        ("2027-01", 31, "2027-01-31"),
    ] {
        assert_eq!(due(month, day).unwrap(), expected);
    }
    assert_eq!(
        month_string(month_number("2026-12").unwrap() + 1).unwrap(),
        "2027-01"
    );
    assert!(month_string(9999 * 12).is_none());
}
#[test]
fn monthly_revisions_keep_identity_and_old_terms_and_inclusive_end() {
    let plan = Plan {
        start_month: "2024-01".into(),
        revisions: vec![
            Revision {
                from_month: "2024-01".into(),
                terms: terms(31),
                end_date: None,
            },
            Revision {
                from_month: "2024-03".into(),
                terms: terms(29),
                end_date: Some("2024-04-29".into()),
            },
        ],
        ended_on: None,
    };
    plan.validate().unwrap();
    assert_eq!(plan.occurrence("2024-02").unwrap().0, "2024-02-29");
    assert_eq!(plan.occurrence("2024-03").unwrap().0, "2024-03-29");
    assert!(plan.occurrence("2024-04").is_some());
    assert!(plan.occurrence("2024-05").is_none());
    assert_ne!(period_id("a", "2024-02"), period_id("b", "2024-02"));
    assert_ne!(period_id("a", "2024-02"), transaction_id("a", "2024-02"));
}
#[test]
fn monthly_window_seeks_far_future_and_jumps_over_closed_revisions() {
    let plan = Plan {
        start_month: "0001-01".into(),
        revisions: vec![
            Revision {
                from_month: "0001-01".into(),
                terms: terms(31),
                end_date: Some("0001-01-31".into()),
            },
            Revision {
                from_month: "9999-12".into(),
                terms: terms(31),
                end_date: None,
            },
        ],
        ended_on: None,
    };
    assert_eq!(
        plan.next(month_number("0001-02").unwrap()).unwrap().1,
        "9999-12-31"
    );
    assert_eq!(
        plan.next(month_number("9999-12").unwrap()).unwrap().1,
        "9999-12-31"
    );
}

fn fixture() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch(
        "CREATE TABLE finance_entries(id TEXT PRIMARY KEY,kind TEXT,version INTEGER,deleted INTEGER,data TEXT,created_at TEXT,updated_at TEXT);
         CREATE TABLE finance_endpoints(id TEXT PRIMARY KEY,account_id TEXT,currency TEXT);
         CREATE TABLE object_changes(sequence INTEGER PRIMARY KEY,entity_type TEXT);
         CREATE TABLE hub_settings(singleton INTEGER, time_zone TEXT);
         INSERT INTO hub_settings VALUES(1,'Asia/Hong_Kong');
         CREATE INDEX finance_period_dates ON finance_entries(json_extract(data,'$.due_date'),id) WHERE kind='bill_period';
         INSERT INTO finance_endpoints VALUES('cny','account','CNY');",
    ).unwrap();
    let save = |id: &str, data: Value| {
        let data: Data = serde_json::from_value(data).unwrap();
        c.execute(
            "INSERT INTO finance_entries VALUES(?1,?2,1,0,?3,'2026-01-01T00:00:00Z','2026-01-01T00:00:00Z')",
            params![id, data.kind(), storage_data(&data).unwrap()],
        ).unwrap();
    };
    save(
        "account",
        json!({"type":"account","name":"test","currencies":[{
            "id":"cny","currency":"CNY","initial":"0","start_date":"2024-01-01"
        }]}),
    );
    let reference = finance::reference(&c).unwrap_or_else(|_| panic!("fixture time zone"));
    let today = dates::date(reference["today"].as_str().unwrap()).unwrap();
    let terms = json!({"name":"monthly","day":today.day(),"kind":"expense","currency":"CNY",
        "endpoint":"cny","amount":"0.00000001","category":"test","note":"x".repeat(8192),"included_in_budget":true});
    for i in 0..8 {
        let id = format!("plan-{i}");
        save(
            &id,
            json!({"type":"bill_plan","start_month":"2024-01","revisions":[{
            "from_month":"2024-01","terms":terms,"end_date":null
        }],"ended_on":null}),
        );
        if i < 2 {
            save(
                &period_id(&id, "2024-01"),
                json!({"type":"bill_period","plan_id":id,"month":"2024-01",
                "due_date":due("2024-01",today.day()).unwrap(),"plan_version":1,"terms":terms,
                "handled_at":"2026-01-01T00:00:00Z","handling":{"status":"skipped"}}),
            );
        }
    }
    c
}

// The former eager projection path is retained only as an output/count oracle.
fn eager(c: &Connection, q: &Periods, reference: &Value, bounds: &Value) -> Value {
    let start = bounds["start_date"].as_str().unwrap();
    let end = bounds["end_date"].as_str().unwrap();
    let mut result = Vec::new();
    let mut examined = 0;
    if start <= end && q.status == "processed" {
        let mut stmt = c.prepare(&format!(
            "SELECT {COLUMNS} FROM finance_entries INDEXED BY finance_period_dates WHERE kind='bill_period' AND json_extract(data,'$.due_date')>=?1 AND json_extract(data,'$.due_date')<=?2 AND (json_extract(data,'$.due_date'),id)>(?3,?4) AND (?5 IS NULL OR json_extract(data,'$.plan_id')=?5) ORDER BY json_extract(data,'$.due_date'),id LIMIT ?6"
        )).unwrap();
        for s in stmt
            .query_map(
                params![
                    start,
                    end,
                    q.after_date,
                    q.after_id,
                    q.plan_id,
                    q.limit as i64 + 1
                ],
                row,
            )
            .unwrap()
        {
            let s = s.unwrap();
            let Some(Data::BillPeriod { period }) = &s.data else {
                panic!("period")
            };
            let plan = get(c, &period.plan_id)
                .unwrap_or_else(|_| panic!("plan query failed"))
                .unwrap();
            result.push(
                projection(c, &plan, &period.month, reference)
                    .unwrap_or_else(|_| panic!("period projection failed")),
            );
            examined += 1;
        }
    } else if start <= end {
        let plans = if let Some(id) = &q.plan_id {
            get(c, id)
                .unwrap_or_else(|_| panic!("plan query failed"))
                .into_iter()
                .filter(|s| s.kind == "bill_plan" && !s.deleted)
                .collect::<Vec<_>>()
        } else {
            c.prepare(&format!("SELECT {COLUMNS} FROM finance_entries WHERE kind='bill_plan' AND deleted=0 ORDER BY id LIMIT 1001"))
                .unwrap().query_map([],row).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap()
        };
        for s in plans {
            let Some(Data::BillPlan { plan }) = &s.data else {
                panic!("plan")
            };
            let lower = start.max(q.after_date.as_str());
            let mut n = month_number(&lower[..7]).unwrap();
            let mut found = 0;
            while let Some((month, date, _)) = plan.next(n) {
                if date.as_str() > end {
                    break;
                }
                n = month + 1;
                examined += 1;
                let month = month_string(month).unwrap();
                let id = period_id(&s.id, &month);
                if date.as_str() < start
                    || (date.as_str(), id.as_str()) <= (q.after_date.as_str(), q.after_id.as_str())
                    || get(c, &id)
                        .unwrap_or_else(|_| panic!("period query failed"))
                        .is_some()
                {
                    continue;
                }
                result.push(
                    projection(c, &s, &month, reference)
                        .unwrap_or_else(|_| panic!("period projection failed")),
                );
                found += 1;
                if found > q.limit {
                    break;
                }
            }
        }
        result.sort_by(|a, b| {
            (a["due_date"].as_str(), a["id"].as_str())
                .cmp(&(b["due_date"].as_str(), b["id"].as_str()))
        });
    }
    let more = result.len() > q.limit;
    result.truncate(q.limit);
    let next = result
        .last()
        .map(|p| json!({"after_date":p["due_date"],"after_id":p["id"]}));
    json!({"periods":result,"has_more":more,"next":next,"reference":reference,"reference_sequence":0,
        "examined":examined,"bounds":bounds,"status":q.status})
}

fn compare(c: &Connection, query: Value) -> Value {
    PROJECTIONS.with(|n| n.set(0));
    let actual = periods(c, serde_json::from_value(query.clone()).unwrap())
        .unwrap_or_else(|_| panic!("period page failed"))
        .body;
    let projected = PROJECTIONS.with(|n| n.replace(0));
    let expected = eager(
        c,
        &serde_json::from_value(query).unwrap(),
        &actual["reference"],
        &actual["bounds"],
    );
    let eager_projected = PROJECTIONS.with(|n| n.replace(0));
    assert_eq!(actual, expected);
    assert_eq!(projected, actual["periods"].as_array().unwrap().len());
    assert!(eager_projected >= projected);
    if actual["status"] == "overdue" {
        assert_eq!((eager_projected, projected), (32, 3));
        assert_eq!(actual["examined"], 34);
        eprintln!(
            "finance bill projections={eager_projected} -> {projected}; examined=34 unchanged; complete page JSON equal"
        );
    }
    actual
}

#[test]
fn finance_bill_pages_only_project_returned_items_with_identical_filters_and_order() {
    let c = fixture();
    let query =
        json!({"status":"overdue","limit":3,"start_date":"2024-01-01","end_date":"2024-12-31"});
    let first = compare(&c, query.clone());
    let mut next = query;
    next["status"] = json!("pending");
    next["after_date"] = first["next"]["after_date"].clone();
    next["after_id"] = first["next"]["after_id"].clone();
    next["at_sequence"] = first["reference_sequence"].clone();
    next["at_today"] = first["reference"]["today"].clone();
    let second = compare(&c, next);
    assert!(first["periods"].as_array().unwrap().iter().all(|a| {
        second["periods"]
            .as_array()
            .unwrap()
            .iter()
            .all(|b| a["id"] != b["id"])
    }));
    for query in [
        json!({"status":"due","limit":3}),
        json!({"status":"future","limit":3,"start_date":"9999-08-01","end_date":"9999-12-31"}),
        json!({"status":"pending","plan_id":"plan-0","limit":2,"start_date":"2024-02-01","end_date":"2024-05-31"}),
        json!({"status":"processed","limit":1}),
    ] {
        compare(&c, query);
    }
}
