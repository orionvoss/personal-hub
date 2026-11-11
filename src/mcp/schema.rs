//! Discoverable task tools and executable JSON Schema 2020-12 contracts.
use rmcp::model::{Tool, ToolAnnotations};
use serde_json::{Map, Value, json};
use std::{collections::BTreeMap, sync::Arc};

pub(super) struct Definition {
    pub tool: Tool,
    pub writes: bool,
    pub validator: jsonschema::Validator,
}
pub(super) type Catalog = BTreeMap<String, Definition>;

mod common;
mod finance;
mod mail;
mod material;
mod output;
mod time;
mod vault;
use finance::{account, terms, transaction};
use time::fields::*;

fn object(properties: Value, required: &[&str]) -> Value {
    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
}
fn string() -> Value {
    json!({"type":"string"})
}
fn nullable(schema: Value) -> Value {
    json!({"anyOf":[schema,{"type":"null"}]})
}
fn integer(min: i64, max: i64) -> Value {
    json!({"type":"integer","minimum":min,"maximum":max})
}
fn id() -> Value {
    json!({"type":"string","pattern":"^[A-Za-z0-9_-]{1,64}$"})
}
fn date() -> Value {
    json!({"type":"string","pattern":"^[0-9]{4}-[0-9]{2}-[0-9]{2}$"})
}
fn month() -> Value {
    json!({"type":"string","pattern":"^[0-9]{4}-[0-9]{2}$"})
}
fn amount() -> Value {
    json!({"type":"string","pattern":"^[+-]?[0-9]+(\\.[0-9]+)?$","maxLength":128,"description":"精确十进制字符串，最多八位有效小数；禁止浮点/科学计数，范围由正式 API 检查。"})
}
fn choices(values: &[&str]) -> Value {
    json!({"type":"string","enum":values})
}
fn add(c: &mut Catalog, name: &str, description: &str, writes: bool, schema: Value) {
    let mut schema = schema;
    schema["$schema"] = json!("https://json-schema.org/draft/2020-12/schema");
    let validator = jsonschema::validator_for(&schema).expect("static input schema");
    let mut tool = Tool::new(
        name.to_owned(),
        description.to_owned(),
        schema.as_object().unwrap().clone(),
    );
    tool.output_schema = Some(Arc::new(
        output::schema(name, writes).as_object().unwrap().clone(),
    ));
    tool.annotations = Some(ToolAnnotations::from_raw(
        None,
        Some(!writes && name != "baseline_sync"),
        Some(writes),
        Some(true),
        Some(false),
    ));
    c.insert(
        name.to_owned(),
        Definition {
            tool,
            writes,
            validator,
        },
    );
}
fn write(
    c: &mut Catalog,
    name: &str,
    description: &str,
    fields: Value,
    required: &[&str],
    destructive: bool,
    create: bool,
) {
    let mut props = fields.as_object().unwrap().clone();
    props.insert("request_id".into(), id());
    props.insert("id".into(), id());
    props.insert(
        "base_version".into(),
        if create {
            json!({"const":0})
        } else {
            integer(1, i64::MAX)
        },
    );
    let mut req = vec!["request_id", "id", "base_version"];
    req.extend_from_slice(required);
    if destructive {
        props.insert(
            "confirm".into(),
            json!({"const":true,"description":"仅在用户明确授权本次操作后传 true。"}),
        );
        req.push("confirm");
    }
    add(
        c,
        name,
        &format!(
            "{description} 稳定 request_id/id/base_version；冲突先重读，未知用 retry_operation；省略的修改字段保留，清空必须显式 null。"
        ),
        true,
        object(Value::Object(props), &req),
    );
}

pub(super) fn catalog() -> Catalog {
    let mut c = Catalog::new();
    common::add_tools(&mut c);
    time::add_tools(&mut c);
    finance::add_tools(&mut c);
    material::add_tools(&mut c);
    mail::add_tools(&mut c);
    vault::add_tools(&mut c);
    c
}

pub(super) fn query(arguments: &Value) -> Vec<(String, String)> {
    arguments
        .as_object()
        .unwrap()
        .iter()
        .map(|(key, value)| {
            (
                key.clone(),
                value
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| value.to_string()),
            )
        })
        .collect()
}

pub(super) fn merge(current: &Value, patch: &Value) -> Value {
    let mut result = current.as_object().cloned().unwrap_or_default();
    for (key, value) in patch.as_object().unwrap() {
        result.insert(key.clone(), value.clone());
    }
    Value::Object(result)
}

pub(super) fn envelope(outcome: &str, summary: &str, data: Value, error: Option<&str>) -> Value {
    json!({"outcome":outcome,"summary":summary,"data":data,"error":error})
}

pub(super) fn object_map(value: &Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}
