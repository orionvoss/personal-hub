//! Typed paged client state and record mutation helpers.
use super::*;

pub(crate) fn put(request_id: &str, record_id: &str, version: i64, content: &str) -> Value {
    json!({"request_id": request_id, "record_id": record_id, "base_version": version,
        "operation": {"type": "put", "content": content}})
}
pub(crate) fn delete(request_id: &str, record_id: &str, version: i64) -> Value {
    json!({"request_id": request_id, "record_id": record_id, "base_version": version,
        "operation": {"type": "delete"}})
}
pub(crate) fn push(fixture: &Fixture, server: &Server, header: &Path, body: &Value) -> Response {
    request(
        fixture,
        &server.address,
        Some(header),
        "POST",
        "/sync/push",
        Some(body),
    )
}
pub(crate) fn pull(
    fixture: &Fixture,
    server: &Server,
    header: &Path,
    after: i64,
    limit: usize,
) -> Response {
    request(
        fixture,
        &server.address,
        Some(header),
        "GET",
        &format!("/sync/changes?after={after}&limit={limit}"),
        None,
    )
}

// Each simulated terminal pins a generation via /devices/me, retains all typed
// snapshots including tombstones, applies pages before ack, and never changes
// generation or resubmits an old queue on a mismatch.
pub(crate) struct Terminal {
    pub(crate) header: PathBuf,
    pub(crate) cursor: i64,
    pub(crate) state: HashMap<(String, String), Value>,
}
impl Terminal {
    pub(crate) fn new(f: &Fixture, s: &Server, header: PathBuf) -> Self {
        let me = call(f, s, &header, "GET", "/devices/me", None);
        assert_eq!(me.status, 200);
        f.generations.lock().unwrap().insert(
            header.clone(),
            me.body["sync_generation"].as_str().unwrap().to_owned(),
        );
        Self {
            header,
            cursor: 0,
            state: HashMap::new(),
        }
    }
    pub(crate) fn sync(&mut self, f: &Fixture, s: &Server) {
        loop {
            let page = pull(f, s, &self.header, self.cursor, 2);
            assert_eq!(page.status, 200);
            for event in page.body["changes"].as_array().unwrap() {
                let kind = event["entity_type"].as_str().unwrap();
                assert!(
                    matches!(
                        kind,
                        "todo"
                            | "record"
                            | "event"
                            | "series"
                            | "finance"
                            | "project"
                            | "todo_series"
                            | "vault"
                    ),
                    "unsupported business event"
                );
                let snapshot = &event[kind];
                if kind == "finance" {
                    assert!(
                        matches!(
                            snapshot["kind"].as_str(),
                            Some(
                                "account" | "transaction" | "budget" | "bill_plan" | "bill_period"
                            )
                        ),
                        "unsupported finance authority"
                    );
                    if snapshot["kind"] == "bill_period" {
                        assert_eq!(snapshot["version"], 1);
                        assert!(matches!(
                            snapshot["data"]["handling"]["status"].as_str(),
                            Some("confirmed" | "skipped")
                        ));
                    }
                }
                let id = snapshot["id"].as_str().unwrap();
                self.state
                    .insert((kind.to_owned(), id.to_owned()), snapshot.clone());
            }
            let cursor = page.body["next_cursor"].as_i64().unwrap();
            assert_eq!(
                call(
                    f,
                    s,
                    &self.header,
                    "POST",
                    "/sync/ack",
                    Some(&json!({"cursor":cursor}))
                )
                .status,
                200
            );
            self.cursor = cursor;
            if page.body["has_more"] == false {
                break;
            }
        }
    }
    pub(crate) fn item(&self, kind: &str, id: &str) -> &Value {
        &self.state[&(kind.to_owned(), id.to_owned())]
    }
}
