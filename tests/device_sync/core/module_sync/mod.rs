//! Independent, durable per-module clients against the normal HTTP service.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
mod isolation;
mod lifecycle;
mod paging;
mod recovery;

fn post(f: &Fixture, s: &Server, h: &Path, path: &str, body: Value) -> Value {
    let result = call(f, s, h, "POST", path, Some(&body));
    assert_eq!(result.status, 200, "{path}: {}", result.body);
    result.body
}
fn todo(f: &Fixture, s: &Server, h: &Path, id: &str) {
    post(
        f,
        s,
        h,
        "/todos",
        json!({"request_id":id,"id":id,"base_version":0,"title":format!("time-private-{id}")}),
    );
}
fn note(f: &Fixture, s: &Server, h: &Path, id: &str, content: &str) {
    post(
        f,
        s,
        h,
        "/materials/commands",
        json!({"request_id":id,"material_id":id,"base_version":0,"operation":{"type":"create","kind":"note","data":{"title":id,"collection":"","tags":[],"links":[],"content":content,"url":null,"file":null}}}),
    );
}
fn account(f: &Fixture, s: &Server, h: &Path, id: &str) {
    post(
        f,
        s,
        h,
        "/finance/commands",
        json!({"request_id":id,"id":id,"base_version":0,"operation":{"type":"put","data":{"type":"account","name":format!("finance-private-{id}"),"currencies":[{"id":format!("{id}-cny"),"currency":"CNY","initial":"0.00000001","start_date":"2024-01-01"}]}}}),
    );
}
fn event_data() -> Value {
    json!({"title":"time-private-event","description":"time-private-description","location":"","time":{"type":"all_day","start_date":"2024-01-01","end_date":"2024-01-02"}})
}
fn seed_domains(f: &Fixture, s: &Server, h: &Path) {
    todo(f, s, h, "initial-todo");
    account(f, s, h, "wallet");
    note(f, s, h, "initial-note", "material-private-content");
    post(
        f,
        s,
        h,
        "/events",
        json!({"request_id":"event","id":"event","base_version":0,"data":event_data()}),
    );
    post(
        f,
        s,
        h,
        "/mail/accounts",
        json!({"request_id":"mailbox","id":"mailbox","base_version":0,"provider":"graph","config_id":"graph","label":"mail-private-account"}),
    );
    post(
        f,
        s,
        h,
        "/projects",
        json!({"request_id":"project","id":"project","base_version":0,"data":{"kind":"project","title":"time-private-project","description":"","start_date":null,"end_date":null,"parent_id":null}}),
    );
    post(
        f,
        s,
        h,
        "/vault/header",
        json!({"request_id":"header","base_version":0,"data":{"format":1,"vault_id":"isolated-vault","key_id":"key","kdf":{"name":"PBKDF2","hash":"SHA-256","iterations":600000,"salt":STANDARD.encode([1u8;16])},"wrap":{"iv":STANDARD.encode([2u8;12]),"ciphertext":STANDARD.encode([3u8;48])}}}),
    );
    post(
        f,
        s,
        h,
        "/event-series",
        json!({"request_id":"series","id":"series","base_version":0,"data":event_data(),"rule":{"frequency":"monthly","interval":1,"weekdays":[],"ending":{"type":"count","count":4}}}),
    );
    post(
        f,
        s,
        h,
        "/todo-series",
        json!({"request_id":"todo-series","id":"todo-series","base_version":0,"data":{"title":"time-private-repeat","start_date":"2024-01-01","ended_on":null,"rule":{"frequency":"daily","interval":1,"weekdays":[],"ending":{"type":"count","count":4}},"relations":{"parent_id":null,"primary_project_id":"project","project_ids":[]}}}),
    );
    post(
        f,
        s,
        h,
        "/mail/drafts",
        json!({"request_id":"draft","id":"draft","base_version":0,"data":{"account_id":"mailbox","mode":"new","source_message_id":null,"to":[],"cc":[],"bcc":[],"subject":"mail-private-subject","body_text":"mail-private-body","attachments":[],"tags":[],"links":[]}}),
    );
    post(
        f,
        s,
        h,
        "/vault/items",
        json!({"request_id":"vault-item","id":"vault-item","base_version":0,"data":{"format":1,"vault_id":"isolated-vault","key_id":"key","revision_id":"revision-one","iv":STANDARD.encode([4u8;12]),"ciphertext":STANDARD.encode([5u8;32])}}),
    );
}
