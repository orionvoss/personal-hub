use super::*;
fn data(title: &str, parent: Option<&str>) -> Value {
    json!({"kind":"project","title":title,"description":null,"start_date":null,"end_date":null,"parent_id":parent})
}
fn links(parent: Option<&str>, primary: Option<&str>, ids: &[&str]) -> Value {
    json!({"parent_id":parent,"primary_project_id":primary,"project_ids":ids})
}
fn ok(f: &Fixture, s: &Server, h: &Path, method: &str, path: &str, body: Value) -> Value {
    let r = call(f, s, h, method, path, Some(&body));
    assert_eq!(r.status, 200, "{}", r.body);
    r.body
}

mod execution_upgrade;
mod legacy;
mod lifecycle;
mod recovery;
