//! Per-tool success dispatch and the common structured error envelope.
use super::*;

mod common;
mod finance;
mod time;

fn array(items: Value) -> Value {
    json!({"type":"array","items":items})
}
fn reference() -> Value {
    object(
        json!({"as_of":string(),"today":date(),"time_zone":string()}),
        &["as_of", "today", "time_zone"],
    )
}

fn success_data(name: &str, writes: bool) -> Value {
    if name.starts_with("mail_") {
        return super::mail::success(name, writes);
    }
    if name.starts_with("material_") {
        return super::material::success(name, writes);
    }
    if name == "vault_status" {
        return super::vault::success();
    }
    if let Some(data) = common::special(name) {
        return data;
    }
    if writes {
        return time::write(name).unwrap_or_else(|| finance::write(name));
    }
    common::read(name)
        .or_else(|| time::read(name))
        .unwrap_or_else(|| finance::read(name))
}
pub(super) fn schema(name: &str, writes: bool) -> Value {
    let mut schema = object(
        json!({"outcome":choices(&["read","confirmed","failed","unknown","blocked"]),"summary":string(),
        "data":{"type":["object","null"]},"error":{"type":["string","null"]}}),
        &["outcome", "summary", "data", "error"],
    );
    schema["$schema"] = json!("https://json-schema.org/draft/2020-12/schema");
    schema["allOf"] = json!([{"if":{"properties":{"outcome":{"enum":["read","confirmed"]}}},"then":{"properties":{"data":success_data(name,writes)}}}]);
    schema
}
