use super::*;
fn event(title: &str) -> Value {
    json!({"title":title,"description":"共同描述\n","location":"原地点","time":{"type":"all_day","start_date":"2024-01-01","end_date":"2024-01-02"}})
}
fn terms(name: &str) -> Value {
    json!({"name":name,"day":1,"kind":"expense","currency":"CNY","endpoint":"wallet-cny","amount":"1.00000001","category":"日常","note":name,"included_in_budget":true})
}
fn spec(kind: &str, id: &str, key: &str, version: i64, text: &str) -> (String, String, Value) {
    let create = version == 0;
    let (method, path, body) = match kind {
        "record" => ("POST", "/sync/push".into(), put(key, id, version, text)),
        "todo" => {
            if create {
                (
                    "POST",
                    "/todos".into(),
                    json!({"request_id":key,"id":id,"title":text}),
                )
            } else {
                (
                    "PUT",
                    format!("/todos/{id}/details"),
                    json!({"request_id":key,"base_version":version,"title":text,"completed":false,"deadline":null,"plan":null}),
                )
            }
        }
        "event" => {
            if create {
                (
                    "POST",
                    "/events".into(),
                    json!({"request_id":key,"id":id,"data":event(text)}),
                )
            } else {
                (
                    "PUT",
                    format!("/events/{id}"),
                    json!({"request_id":key,"base_version":version,"data":event(text)}),
                )
            }
        }
        "series" => {
            let rule = json!({"frequency":"monthly","interval":1,"weekdays":[],"ending":{"type":"count","count":4}});
            if create {
                (
                    "POST",
                    "/event-series".into(),
                    json!({"request_id":key,"id":id,"data":event(text),"rule":rule}),
                )
            } else {
                (
                    "PUT",
                    format!("/event-series/{id}"),
                    json!({"request_id":key,"base_version":version,"data":event(text),"rule":rule}),
                )
            }
        }
        _ => {
            let operation = match kind {
                "account" => {
                    json!({"type":"put","data":{"type":"account","name":text,"currencies":[{"id":format!("{id}-cny"),"currency":"CNY","initial":"0","start_date":"2024-01-01"}]}})
                }
                "transaction" => {
                    json!({"type":"put","data":{"type":"transaction","kind":"income","date":"2024-01-01","minute":"12:00","from":null,"to":{"endpoint":"wallet-cny","amount":"0.00000001"},"category":"日常","note":text,"included_in_budget":true}})
                }
                "budget" => {
                    let month = match id.chars().last().unwrap() {
                        'a' => "2024-01",
                        'b' => "2024-02",
                        'c' => "2024-03",
                        _ => "2024-04",
                    };
                    json!({"type":"put","data":{"type":"budget","month":month,"currency":"CNY","limit":if text=="old"{"1.00000001"}else{"2.00000002"}}})
                }
                "bill_plan" => {
                    if create {
                        json!({"type":"create_bill","start_month":"2024-01","terms":terms(text),"end_date":null})
                    } else {
                        json!({"type":"edit_bill","terms":terms(text),"end_date":null})
                    }
                }
                _ => panic!("unknown fixture kind"),
            };
            (
                "POST",
                "/finance/commands".into(),
                json!({"request_id":key,"id":id,"base_version":version,"operation":operation}),
            )
        }
    };
    let mut body = body;
    body["base_version"] = json!(version);
    (method.into(), path, body)
}
fn domain(kind: &str) -> &str {
    if matches!(kind, "account" | "transaction" | "budget" | "bill_plan") {
        "finance"
    } else {
        kind
    }
}
fn conflict_id(f: &Fixture, s: &Server, h: &Path, request: &str) -> String {
    let mut after = String::new();
    loop {
        let r = call(
            f,
            s,
            h,
            "GET",
            &format!("/sync/conflicts?include_resolved=true&after={after}"),
            None,
        );
        assert_eq!(r.status, 200);
        for c in r.body["conflicts"].as_array().unwrap() {
            if c["request_id"] == request {
                return c["id"].as_str().unwrap().into();
            }
        }
        assert_eq!(r.body["has_more"], true, "missing durable conflict");
        after = r.body["next_after"].as_str().unwrap().into();
    }
}
mod candidates;
mod decisions;
mod independent_changes;
mod recovery;
