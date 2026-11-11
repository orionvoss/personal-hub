use super::{
    Request, Response, State,
    http::{bytes_response, fail, json_response},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(crate) const CLOUD_PASSWORD: &str = "isolated-cloud-login-password";

fn cloud_bytes(account: i64) -> Vec<u8> {
    format!("Cloud {account}: saved attachment bytes\0").into_bytes()
}
pub(super) fn cloud_message(account: i64, id: i64, kind: i64) -> Value {
    let attachments = if id == 1 {
        vec![
            json!({"attId":1,"emailId":id,"accountId":account,"key":format!("attachments/{account}-1.bin"),"filename":"cloud.bin","mimeType":"application/octet-stream","size":cloud_bytes(account).len(),"type":0,"contentId":null}),
        ]
    } else {
        vec![]
    };
    json!({"emailId":id,"accountId":account,"userId":1,"type":kind,"isDel":0,"name":"Cloud source","sendEmail":"source@example.test","recipient":"[{\"address\":\"cloud@example.test\",\"name\":\"Owner\"}]","toEmail":"cloud@example.test","toName":"Owner","subject":format!("Cloud {account} #{id}"),"text":format!("Complete plain text {account}/{id}"),"content":"<p>Cloud HTML</p>","cc":"[]","bcc":"[]","unread":0,"createTime":"2026-11-10 01:02:03","attList":attachments})
}
pub(super) fn dispatch(
    state: &mut State,
    request: Request,
    path: String,
    query: BTreeMap<String, String>,
    body: Value,
) -> Option<Response> {
    if path == "/api/login" {
        if body["password"] != CLOUD_PASSWORD {
            return Some(json_response(
                200,
                json!({"code":401,"message":"Synthetic login denied"}),
            ));
        }
        return Some(json_response(
            200,
            json!({"code":200,"data":{"token":"isolated-cloud-token"}}),
        ));
    }
    if path.starts_with("/api/") {
        if request.headers.get("authorization").map(String::as_str) != Some("isolated-cloud-token")
        {
            return fail(state, "cloud raw JWT missing");
        }
        let data = match (request.method.as_str(), path.as_str()) {
            ("GET", "/api/account/list") => {
                json!([{"accountId":11,"sort":2,"email":"first@example.test","name":"First"},{"accountId":22,"sort":1,"email":"second@example.test","name":"Second"}])
            }
            ("GET", "/api/email/list") => {
                if query.get("allReceive").map(String::as_str) != Some("0")
                    || query.get("timeSort").map(String::as_str) != Some("0")
                {
                    return fail(state, "cloud account isolation/paging missing");
                }
                let account = query.get("accountId")?.parse::<i64>().ok()?;
                let kind = query.get("type")?.parse::<i64>().ok()?;
                let cursor = query
                    .get("emailId")
                    .and_then(|s| s.parse::<i64>().ok())
                    .unwrap_or(i64::MAX);
                let list = state
                    .cloud
                    .get(&(account, kind))
                    .cloned()
                    .unwrap_or_default();
                let page: Vec<_> = list
                    .iter()
                    .filter(|m| m["emailId"].as_i64().unwrap() < cursor)
                    .take(50)
                    .cloned()
                    .collect();
                json!({"list":page,"total":list.len(),"latestEmail":list.first().cloned().unwrap_or_else(||json!({"emailId":0,"accountId":account,"userId":1}))})
            }
            ("POST", "/api/email/send") => {
                state.send_count += 1;
                let account = body["accountId"].as_i64()?;
                let id = 1000 + state.send_count as i64;
                let mut message = cloud_message(account, id, 1);
                message["subject"] = body["subject"].clone();
                message["text"] = body["text"].clone();
                state
                    .cloud
                    .entry((account, 1))
                    .or_default()
                    .insert(0, message.clone());
                if std::mem::take(&mut state.drop_next_send) {
                    return None;
                }
                json!([message])
            }
            ("PUT", "/api/email/read") => {
                let ids = body["emailIds"].as_array()?;
                for list in state.cloud.values_mut() {
                    for m in list {
                        if ids.contains(&m["emailId"]) {
                            m["unread"] = json!(1);
                        }
                    }
                }
                Value::Null
            }
            ("DELETE", "/api/email/delete") => {
                let id = query.get("emailIds")?.parse::<i64>().ok()?;
                for list in state.cloud.values_mut() {
                    list.retain(|m| m["emailId"] != id);
                }
                Value::Null
            }
            _ if path.starts_with("/api/oss/attachments/") => {
                let key = path.trim_start_matches("/api/oss/attachments/");
                let account = key.split('-').next()?.parse::<i64>().ok()?;
                return Some(bytes_response(
                    "application/octet-stream",
                    cloud_bytes(account),
                ));
            }
            _ => return fail(state, "unsupported cloud path"),
        };
        return Some(json_response(200, json!({"code":200,"data":data})));
    }
    fail(state, "unexpected provider path")
}
