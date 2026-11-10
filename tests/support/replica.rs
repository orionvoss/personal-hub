//! Durable isolated simulation, not a shipped offline client or business authority.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[derive(Deserialize, Serialize, Clone)]
pub(crate) struct LocalOperation {
    pub kind: String,
    pub id: String,
    pub base: Value,
    pub generation: String,
    pub method: String,
    pub path: String,
    pub body: String,
    pub sent: bool,
    pub outcome: Option<Value>,
}
#[derive(Deserialize, Serialize)]
struct DiskReplica {
    format: u8,
    generation: String,
    client_id: String,
    cursor: i64,
    remote: BTreeMap<String, Value>,
    operations: BTreeMap<String, LocalOperation>,
    decisions: BTreeMap<String, Value>,
}
pub(crate) struct Replica {
    file: PathBuf,
    header: PathBuf,
    disk: DiskReplica,
}
impl Replica {
    pub(crate) fn open(f: &Fixture, s: &Server, header: PathBuf, name: &str) -> Self {
        let me = call(f, s, &header, "GET", "/devices/me", None);
        assert_eq!(me.status, 200);
        let file = f.directory.path().join(format!("{name}.replica.json"));
        let disk = if file.exists() {
            serde_json::from_slice::<DiskReplica>(&fs::read(&file).unwrap()).unwrap()
        } else {
            DiskReplica {
                format: 1,
                generation: me.body["sync_generation"].as_str().unwrap().into(),
                client_id: me.body["device_id"].as_str().unwrap().into(),
                cursor: 0,
                remote: BTreeMap::new(),
                operations: BTreeMap::new(),
                decisions: BTreeMap::new(),
            }
        };
        assert_eq!(disk.format, 1);
        assert_eq!(disk.generation, me.body["sync_generation"]);
        assert_eq!(disk.client_id, me.body["device_id"]);
        assert!(disk.cursor >= me.body["acknowledged_cursor"].as_i64().unwrap());
        let replica = Self { file, header, disk };
        replica.save();
        replica
    }
    fn save(&self) {
        let mut temp = NamedTempFile::new_in(self.file.parent().unwrap()).unwrap();
        temp.as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))
            .unwrap();
        serde_json::to_writer(&mut temp, &self.disk).unwrap();
        temp.flush().unwrap();
        temp.as_file().sync_all().unwrap();
        temp.persist(&self.file).unwrap();
        File::open(self.file.parent().unwrap())
            .unwrap()
            .sync_all()
            .unwrap();
    }
    pub(crate) fn item(&self, kind: &str, id: &str) -> &Value {
        &self.disk.remote[&format!("{kind}:{id}")]
    }
    pub(crate) fn operation(&self, id: &str) -> &LocalOperation {
        &self.disk.operations[id]
    }
    pub(crate) fn queue(&mut self, kind: &str, id: &str, method: &str, path: &str, body: Value) {
        let key = body["request_id"].as_str().unwrap().to_owned();
        assert!(!self.disk.operations.contains_key(&key));
        let base = self
            .disk
            .remote
            .get(&format!("{kind}:{id}"))
            .cloned()
            .unwrap_or(Value::Null);
        assert_eq!(
            base["version"].as_i64().unwrap_or(0),
            body["base_version"].as_i64().unwrap()
        );
        self.disk.operations.insert(
            key,
            LocalOperation {
                kind: kind.into(),
                id: id.into(),
                base,
                generation: self.disk.generation.clone(),
                method: method.into(),
                path: path.into(),
                body: body.to_string(),
                sent: false,
                outcome: None,
            },
        );
        self.save();
    }
    pub(crate) fn pull(&mut self, f: &Fixture, s: &Server, page_size: usize) {
        loop {
            let page = request_text_generation(
                f,
                &s.address,
                Some(&self.header),
                "GET",
                &format!("/sync/changes?after={}&limit={page_size}", self.disk.cursor),
                None,
                Some(&self.disk.generation),
            );
            assert_eq!(page.status, 200);
            let mut sequence = self.disk.cursor;
            for change in page.body["changes"].as_array().unwrap() {
                sequence += 1;
                assert_eq!(change["sequence"], sequence);
                let kind = change["entity_type"].as_str().unwrap();
                assert!(matches!(
                    kind,
                    "record" | "todo" | "event" | "series" | "finance" | "project"
                ));
                let snapshot = &change[kind];
                if kind == "finance" {
                    assert!(matches!(
                        snapshot["kind"].as_str().unwrap(),
                        "account" | "transaction" | "budget" | "bill_plan" | "bill_period"
                    ));
                }
                self.disk.remote.insert(
                    format!("{kind}:{}", snapshot["id"].as_str().unwrap()),
                    snapshot.clone(),
                );
            }
            assert_eq!(page.body["next_cursor"], sequence);
            self.disk.cursor = sequence;
            self.save(); // Complete page on durable storage before ack; operations are untouched.
            let ack = request_text_generation(
                f,
                &s.address,
                Some(&self.header),
                "POST",
                "/sync/ack",
                Some(&json!({"cursor":sequence}).to_string()),
                Some(&self.disk.generation),
            );
            assert_eq!(ack.status, 200);
            if page.body["has_more"] == false {
                break;
            }
        }
    }
    pub(crate) fn send(&mut self, f: &Fixture, s: &Server, key: &str, lose_response: bool) -> u16 {
        let op = self.disk.operations.get_mut(key).unwrap();
        if let Some(result) = &op.outcome {
            return result["status"].as_u64().unwrap() as u16;
        }
        op.sent = true;
        self.save();
        let op = &self.disk.operations[key];
        let r = request_text_generation(
            f,
            &s.address,
            Some(&self.header),
            &op.method,
            &op.path,
            Some(&op.body),
            Some(&op.generation),
        );
        if !lose_response && (r.status == 200 || r.status == 409) {
            self.disk.operations.get_mut(key).unwrap().outcome =
                Some(json!({"status":r.status,"body":r.body}));
            self.save();
        }
        r.status
    }
    pub(crate) fn decide(
        &mut self,
        f: &Fixture,
        s: &Server,
        conflict: &str,
        body: Value,
    ) -> Response {
        let key = body["decision_id"].as_str().unwrap().to_owned();
        assert!(!self.disk.decisions.contains_key(&key));
        self.disk.decisions.insert(key, body.clone());
        self.save();
        call(
            f,
            s,
            &self.header,
            "POST",
            &format!("/sync/conflicts/{conflict}/decision"),
            Some(&body),
        )
    }
}
