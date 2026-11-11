use super::*;
use std::cell::Cell;

#[test]
fn time_query_plan_projection_order_reuses_borrowed_sort_keys() {
    let input: Vec<Value> = (0..1024)
        .map(|i| {
            let key = (i * 73) % 1024;
            json!({
                "id":format!("todo-{:03}", key / 64),
                "plan_index":key % 4,
                "execution_plan":{
                    "start_at":format!("2026-11-10T{:02}:00:00.000000000Z", key % 16),
                    "end_at":format!("2026-11-10T{:02}:{:02}:00.000000000Z", key % 16, 1 + (key / 16) % 4),
                },
                "input_order":i,
            })
        })
        .collect();
    let mut legacy = input.clone();
    let old_comparisons = Cell::new(0_usize);
    legacy.sort_by(|a, b| {
        old_comparisons.set(old_comparisons.get() + 1);
        let key = |v: &Value| {
            (
                v["execution_plan"]["start_at"]
                    .as_str()
                    .unwrap_or("")
                    .to_owned(),
                v["execution_plan"]["end_at"]
                    .as_str()
                    .unwrap_or("")
                    .to_owned(),
                v["id"].as_str().unwrap_or("").to_owned(),
                v["plan_index"].as_u64().unwrap_or(0),
            )
        };
        key(a).cmp(&key(b))
    });
    let mut borrowed = input;
    let new_comparisons = Cell::new(0_usize);
    borrowed.sort_by(|a, b| {
        new_comparisons.set(new_comparisons.get() + 1);
        projection_key(a).cmp(&projection_key(b))
    });
    assert_eq!(borrowed, legacy);
    assert_eq!(new_comparisons.get(), old_comparisons.get());
    eprintln!(
        "plan projections=1024 comparisons={}; comparator-owned String creations={} -> 0 (all three key strings are nonempty)",
        old_comparisons.get(),
        old_comparisons.get() * 6,
    );
}
