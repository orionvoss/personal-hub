use super::*;

pub(super) fn prepare_mail(tool: &str, a: &Value) -> Result<(String, String, Value), Fault> {
    let id = a["id"].as_str().unwrap();
    let path = match tool {
        "mail_queue" => "/mail/operations".to_owned(),
        "mail_execute" => format!("/mail/operations/{id}/execute"),
        "mail_resolve" => format!("/mail/operations/{id}/resolve"),
        _ => "/mail/commands".to_owned(),
    };
    let mut body = json!({"request_id":a["request_id"],"base_version":a["base_version"]});
    match tool {
        "mail_queue" => {
            body["id"] = a["id"].clone();
            body["account_id"] = a["account_id"].clone();
            body["action"] = a["action"].clone();
            body["confirm"] = json!(true);
        }
        "mail_execute" => body["confirm"] = json!(true),
        "mail_resolve" => {
            body["confirm"] = json!(true);
            body["resolution"] = a["resolution"].clone();
        }
        _ => {
            body["mail_object_id"] = a["id"].clone();
            body["operation"] = match tool {
                "mail_draft_create" => json!({"type":"create_draft","data":a["data"]}),
                "mail_draft_update" => json!({"type":"replace_draft","data":a["data"]}),
                "mail_draft_delete" => json!({"type":"delete_draft"}),
                "mail_organize" => json!({"type":"annotate","local":a["local"]}),
                _ => return Err(Fault::local("unknown_tool")),
            };
        }
    }
    Ok(("POST".into(), path, body))
}
