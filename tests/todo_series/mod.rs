use super::*;
mod conflicts;
mod lifecycle;
mod upgrade;

fn ok(f: &Fixture, s: &Server, h: &Path, method: &str, path: &str, body: Value) -> Value {
    let response = call(f, s, h, method, path, Some(&body));
    assert_eq!(response.status, 200, "{}", response.body);
    response.body
}
