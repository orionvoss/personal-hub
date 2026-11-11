//! Durable module-only test client; no Android implementation or cross-module store.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub(crate) fn module_login(
    f: &Fixture,
    s: &Server,
    key: &str,
    scope: &str,
    client: Option<Value>,
) -> Response {
    let h = f.header(
        &format!("module-login-{}.headers", process::random_hex()),
        &format!("X-Personal-Hub-Login: 1\nOrigin: http://{}\n", s.address),
    );
    let mut body = json!({"access_key":key,"program":true,"sync_scope":scope});
    if let Some(client) = client {
        body["client"] = client;
    }
    call(f, s, &h, "POST", "/auth/login", Some(&body))
}

pub(crate) fn module_header(f: &Fixture, login: &Response) -> PathBuf {
    let original = program_header(f, login);
    f.header(
        &format!("module-{}.headers", process::random_hex()),
        &(fs::read_to_string(original).unwrap() + "X-Personal-Hub-Module-Sync-Protocol: 1\n"),
    )
}

pub(crate) fn scope_for_kind(kind: &str) -> &str {
    match kind {
        "todo" | "event" | "series" | "project" | "todo_series" => "time",
        "finance" | "material" | "mail" | "vault" => kind,
        _ => panic!("unknown module snapshot kind: {kind}"),
    }
}

#[derive(Serialize, Deserialize)]
struct ModuleDisk {
    format: u8,
    scope: String,
    client_id: String,
    generation: String,
    cursor: i64,
    records: BTreeMap<String, Value>,
}

pub(crate) struct ModuleReplica {
    pub(crate) header: PathBuf,
    pub(crate) path: PathBuf,
    disk: ModuleDisk,
}

impl ModuleReplica {
    pub(crate) fn open(f: &Fixture, s: &Server, header: PathBuf, scope: &str) -> Self {
        let me = call(f, s, &header, "GET", "/devices/me", None);
        assert_eq!(me.status, 200);
        assert_eq!(me.body["sync_scope"], scope);
        assert_eq!(me.body["module_sync_protocol"], 1);
        let path = f
            .directory
            .path()
            .join(format!("{scope}-module-client.json"));
        let disk: ModuleDisk = if path.exists() {
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap()
        } else {
            ModuleDisk {
                format: 1,
                scope: scope.into(),
                client_id: me.body["device_id"].as_str().unwrap().into(),
                generation: me.body["sync_generation"].as_str().unwrap().into(),
                cursor: 0,
                records: BTreeMap::new(),
            }
        };
        assert_eq!(disk.format, 1);
        assert_eq!(disk.scope, scope);
        assert_eq!(disk.client_id, me.body["device_id"]);
        assert_eq!(disk.generation, me.body["sync_generation"]);
        assert!(disk.cursor >= me.body["acknowledged_cursor"].as_i64().unwrap());
        let replica = Self { header, path, disk };
        replica.persist();
        replica
    }
    fn persist(&self) {
        let mut file = NamedTempFile::new_in(self.path.parent().unwrap()).unwrap();
        file.as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))
            .unwrap();
        serde_json::to_writer(&mut file, &self.disk).unwrap();
        file.flush().unwrap();
        file.as_file().sync_all().unwrap();
        file.persist(&self.path).unwrap();
        File::open(self.path.parent().unwrap())
            .unwrap()
            .sync_all()
            .unwrap();
    }
    pub(crate) fn cursor(&self) -> i64 {
        self.disk.cursor
    }
    pub(crate) fn records(&self) -> &BTreeMap<String, Value> {
        &self.disk.records
    }
    pub(crate) fn request(
        &self,
        f: &Fixture,
        s: &Server,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Response {
        request_text_generation(
            f,
            &s.address,
            Some(&self.header),
            method,
            path,
            body.map(Value::to_string).as_deref(),
            Some(&self.disk.generation),
        )
    }
    pub(crate) fn page(&self, f: &Fixture, s: &Server, limit: usize) -> Response {
        self.request(
            f,
            s,
            "GET",
            &format!(
                "/sync/modules/{}/changes?after={}&limit={limit}",
                self.disk.scope, self.disk.cursor
            ),
            None,
        )
    }
    pub(crate) fn accept(&mut self, page: &Response) {
        assert_eq!(page.status, 200, "{}", page.body);
        let mut last = self.disk.cursor;
        for change in page.body["changes"].as_array().unwrap() {
            let sequence = change["sequence"].as_i64().unwrap();
            assert!(
                sequence > last,
                "module sequence must advance across global gaps"
            );
            last = sequence;
            let kind = change["entity_type"].as_str().unwrap();
            assert_eq!(scope_for_kind(kind), self.disk.scope, "other module leaked");
            let snapshot = &change[kind];
            let key = format!("{kind}:{}", snapshot["id"].as_str().unwrap());
            let previous = self
                .disk
                .records
                .get(&key)
                .map_or(0, |s| s["version"].as_i64().unwrap());
            assert_eq!(snapshot["version"], previous + 1);
            self.disk.records.insert(key, snapshot.clone());
        }
        let next = page.body["next_cursor"].as_i64().unwrap();
        assert!(next >= last && next <= page.body["high_watermark"].as_i64().unwrap());
        self.disk.cursor = next;
        self.persist();
    }
    pub(crate) fn ack(&self, f: &Fixture, s: &Server) -> Response {
        self.request(
            f,
            s,
            "POST",
            &format!("/sync/modules/{}/ack", self.disk.scope),
            Some(&json!({"cursor":self.disk.cursor})),
        )
    }
    pub(crate) fn sync(&mut self, f: &Fixture, s: &Server, limit: usize) {
        let me = self.request(f, s, "GET", "/devices/me", None);
        assert_eq!(me.status, 200);
        if me.body["acknowledged_cursor"].as_i64().unwrap() < self.disk.cursor {
            assert_eq!(
                self.ack(f, s).status,
                200,
                "resume durable page before pulling"
            );
        }
        loop {
            let page = self.page(f, s, limit);
            self.accept(&page);
            let ack = self.ack(f, s);
            assert_eq!(ack.status, 200, "{}", ack.body);
            assert_eq!(ack.body["acknowledged_cursor"], self.disk.cursor);
            if page.body["has_more"] == false {
                break;
            }
        }
        let disk: ModuleDisk = serde_json::from_slice(&fs::read(&self.path).unwrap()).unwrap();
        assert_eq!(disk.cursor, self.disk.cursor);
        assert_eq!(disk.records, self.disk.records);
        for key in disk.records.keys() {
            assert_eq!(scope_for_kind(key.split(':').next().unwrap()), disk.scope);
        }
    }
}
