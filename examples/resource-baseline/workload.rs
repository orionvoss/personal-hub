//! Synthetic HTTP inputs and untimed checks of the measured read targets.
use crate::{Result, http::Api};
use serde_json::{Value, json};
use std::time::Instant;

const NORMAL_TEXT: &str = "Synthetic resource sample. ";
const NORMAL_REPEATS: usize = 320;
const DEEP_PAGE_ITEMS: usize = 25;
pub const NORMAL_NOTE_BYTES: usize = NORMAL_TEXT.len() * NORMAL_REPEATS;
pub const LARGE_NOTE_BYTES: usize = 64 * 1024;
pub const LARGE_NOTE_EVERY: usize = 16;

pub async fn seed(api: &Api, objects: usize) -> Result<f64> {
    let start = Instant::now();
    let normal = NORMAL_TEXT.repeat(NORMAL_REPEATS);
    let escaped = "\u{1}".repeat(LARGE_NOTE_BYTES);
    for n in 0..objects {
        let index = n / 2;
        let response = if n.is_multiple_of(2) {
            let id = format!("todo-{index:06}");
            api.post(
                "/todos",
                &json!({"request_id":id,"id":id,"base_version":0,
                "title":format!("Synthetic task {index}")}),
            )
            .await?
        } else {
            let id = format!("note-{index:06}");
            api.post("/materials/commands",&json!({"request_id":id,"material_id":id,"base_version":0,
                "operation":{"type":"create","kind":"note","data":{"title":format!("Synthetic note {index}"),
                    "collection":"Resource sample","tags":[],"links":[],"url":null,"file":null,
                    "content":if index.is_multiple_of(LARGE_NOTE_EVERY) { &escaped } else { &normal }}}})).await?
        };
        if response.body["sequence"] != (n + 1) as u64 {
            return Err("seed_sequence_mismatch");
        }
    }
    Ok(start.elapsed().as_secs_f64() * 1000.0)
}

pub fn deep_path(notes: usize) -> String {
    // At the minimum workload (25 notes), the last page is also the first page.
    let start = notes.saturating_sub(DEEP_PAGE_ITEMS);
    match start.checked_sub(1) {
        Some(after) => format!("/materials/entries?after=note-{after:06}&limit={DEEP_PAGE_ITEMS}"),
        None => format!("/materials/entries?limit={DEEP_PAGE_ITEMS}"),
    }
}

pub fn check(name: &str, body: &Value, objects: usize) -> Result<()> {
    let notes = objects / 2;
    match name {
        "sequential_read" => {
            let index = objects.div_ceil(2) - 1;
            let expected = json!({"todo":{"id":format!("todo-{index:06}"),"version":1,
                "deleted":false,"title":format!("Synthetic task {index}"),"completed":false}});
            if body != &expected {
                return Err("warmup_todo_mismatch");
            }
        }
        "exact_reference" => {
            if body["item"]["kind"] != "material"
                || body["item"]["id"] != format!("note-{:06}", notes - 1)
                || body["sequence"] != objects as u64
            {
                return Err("warmup_reference_mismatch");
            }
        }
        "deep_page" => {
            let items = body["items"]
                .as_array()
                .ok_or("warmup_page_shape_invalid")?;
            let start = notes.saturating_sub(DEEP_PAGE_ITEMS);
            if items.len() != notes - start
                || body["has_more"] != false
                || body.get("next_after") != Some(&Value::Null)
                || body["sequence"] != objects as u64
            {
                return Err("warmup_page_cursor_mismatch");
            }
            for (item, index) in items.iter().zip(start..notes) {
                let expected_bytes = if index.is_multiple_of(LARGE_NOTE_EVERY) {
                    LARGE_NOTE_BYTES
                } else {
                    NORMAL_NOTE_BYTES
                };
                if item["id"] != format!("note-{index:06}")
                    || item["kind"] != "note"
                    || item["version"] != 1
                    || item["deleted"] != false
                    || item["data"]["content"].as_str().map(str::len) != Some(expected_bytes)
                {
                    return Err("warmup_page_content_mismatch");
                }
            }
        }
        _ => return Err("unknown_read_workload"),
    }
    Ok(())
}
