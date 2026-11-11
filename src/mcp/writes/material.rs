use super::*;

pub(super) fn prepare_material(tool: &str, a: &Value) -> Result<(String, String, Value), Fault> {
    let operation = match tool {
        "material_create" => json!({"type":"create","kind":a["kind"],"data":a["data"]}),
        "material_update" => json!({"type":"replace","data":a["data"]}),
        "material_delete" => json!({"type":"delete"}),
        _ => return Err(Fault::local("unknown_tool")),
    };
    Ok((
        "POST".into(),
        "/materials/commands".into(),
        json!({"request_id":a["request_id"],"material_id":a["id"],"base_version":a["base_version"],"operation":operation}),
    ))
}
