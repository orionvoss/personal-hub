//! Curl HTTP helpers, owner access-key helpers and typed sync client helpers.
use super::*;

pub(crate) const WRONG_KEY: &str =
    "phubk2_0000000000000000000000000000000000000000000000000000000000000000";

pub(crate) struct Response {
    pub(crate) status: u16,
    pub(crate) body: Value,
    pub(crate) bytes: Vec<u8>,
    pub(crate) headers: String,
}

pub(crate) fn request(
    fixture: &Fixture,
    address: &str,
    header: Option<&Path>,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Response {
    let text = body.map(Value::to_string);
    request_text(fixture, address, header, method, path, text.as_deref())
}

pub(crate) fn request_text(
    fixture: &Fixture,
    address: &str,
    header: Option<&Path>,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> Response {
    // Each simulated terminal discovers history once via HTTP and pins it. Never
    // refresh an already-known generation automatically after restore.
    let generation = if path.starts_with("/sync/")
        || path.starts_with("/todos")
        || path.starts_with("/todo-series")
        || path.starts_with("/projects")
        || path.starts_with("/finance/")
        || path.starts_with("/vault/")
        || path.starts_with("/mail/")
        || path.starts_with("/materials/")
        || path.starts_with("/search")
        || path.starts_with("/references")
        || path.starts_with("/events")
        || path.starts_with("/event-series")
        || path.starts_with("/calendar/")
    {
        header.and_then(|header| {
            let mut generations = fixture.generations.lock().unwrap();
            if let Some(generation) = generations.get(header) {
                return Some(generation.clone());
            }
            let me = request_text(fixture, address, Some(header), "GET", "/auth/context", None);
            if me.status != 200 {
                return None;
            }
            let generation = me.body["sync_generation"].as_str().unwrap().to_owned();
            generations.insert(header.to_owned(), generation.clone());
            Some(generation)
        })
    } else {
        None
    };
    request_text_generation(
        fixture,
        address,
        header,
        method,
        path,
        body,
        generation.as_deref(),
    )
}

pub(crate) fn request_text_generation(
    fixture: &Fixture,
    address: &str,
    header: Option<&Path>,
    method: &str,
    path: &str,
    body: Option<&str>,
    generation: Option<&str>,
) -> Response {
    request_headers(
        fixture,
        address,
        header,
        method,
        path,
        body,
        (generation, Some(SYNC_PROTOCOL)),
    )
}

pub(crate) fn request_headers(
    fixture: &Fixture,
    address: &str,
    header: Option<&Path>,
    method: &str,
    path: &str,
    body: Option<&str>,
    protocol: (Option<&str>, Option<&str>),
) -> Response {
    let (generation, protocol) = protocol;
    let headers_file = NamedTempFile::new_in(fixture.directory.path()).unwrap();
    let response_file = NamedTempFile::new_in(fixture.directory.path()).unwrap();
    let mut data = NamedTempFile::new_in(fixture.directory.path()).unwrap();
    let mut command = Command::new("curl");
    command
        .args([
            "--noproxy",
            "*",
            "--silent",
            "--show-error",
            "--max-time",
            "6",
            "--request",
            method,
            "--header",
            "Content-Type: application/json",
            "--write-out",
            "%{http_code}",
            "--output",
        ])
        .arg(response_file.path())
        .arg("--dump-header")
        .arg(headers_file.path());
    if let Some(header) = header {
        command
            .arg("--header")
            .arg(format!("@{}", header.display()));
    }
    if let Some(protocol) = protocol {
        command
            .arg("--header")
            .arg(format!("X-Personal-Hub-Sync-Protocol: {protocol}"));
    }
    if let Some(generation) = generation {
        command
            .arg("--header")
            .arg(format!("X-Personal-Hub-Generation: {generation}"));
    }
    if let Some(body) = body {
        data.write_all(body.as_bytes()).unwrap();
        data.flush().unwrap();
        command
            .arg("--data-binary")
            .arg(format!("@{}", data.path().display()));
    }
    let output = command
        .arg(format!("http://{address}{path}"))
        .output()
        .unwrap();
    assert!(output.status.success(), "curl request failed");
    let status = String::from_utf8(output.stdout).unwrap().parse().unwrap();
    let bytes = fs::read(response_file.path()).unwrap();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    Response {
        status,
        body,
        bytes,
        headers: fs::read_to_string(headers_file.path()).unwrap(),
    }
}

pub(crate) fn call(
    f: &Fixture,
    s: &Server,
    h: &Path,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Response {
    request(f, &s.address, Some(h), method, path, body)
}

pub(crate) fn calendar_range(
    f: &Fixture,
    s: &Server,
    h: &Path,
    start: &str,
    end: &str,
    zone: &str,
) -> Response {
    call(
        f,
        s,
        h,
        "GET",
        &format!("/events?start_date={start}&end_date={end}&time_zone={zone}"),
        None,
    )
}

pub(crate) fn assert_http_gates(
    f: &Fixture,
    s: &Server,
    h: &Path,
    routes: &[(&str, &str, Option<&str>)],
) {
    let generation = f.generation();
    let bad_gen = "f".repeat(64);
    for &(method, path, body) in routes {
        let unauth = request_headers(
            f,
            &s.address,
            None,
            method,
            path,
            body,
            (Some(&generation), Some(SYNC_PROTOCOL)),
        );
        assert_eq!(unauth.status, 401, "{method} {path}");
        let missing_gen = request_headers(
            f,
            &s.address,
            Some(h),
            method,
            path,
            body,
            (None, Some(SYNC_PROTOCOL)),
        );
        assert_eq!(missing_gen.status, 400, "{method} {path}");
        assert_eq!(missing_gen.body["error"], "sync_generation_required");
        let wrong_gen = request_headers(
            f,
            &s.address,
            Some(h),
            method,
            path,
            body,
            (Some(&bad_gen), Some(SYNC_PROTOCOL)),
        );
        assert_eq!(wrong_gen.status, 409, "{method} {path}");
        assert_eq!(wrong_gen.body["error"], "sync_generation_mismatch");
        let old_proto = request_headers(
            f,
            &s.address,
            Some(h),
            method,
            path,
            body,
            (Some(&generation), Some("14")),
        );
        assert_eq!(old_proto.status, 409, "{method} {path}");
        assert_eq!(old_proto.body["error"], "sync_protocol_upgrade_required");
    }
}

pub(crate) fn login_command(f: &Fixture, args: &[&str], key: &str) -> Output {
    login_command_with(f.command(), args, key)
}

pub(crate) fn login_command_with(mut command: Command, args: &[&str], key: &str) -> Output {
    let mut child = command
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(key.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(!String::from_utf8_lossy(&out.stdout).contains(key));
    assert!(!String::from_utf8_lossy(&out.stderr).contains(key));
    out
}

pub(crate) fn owner_terminal(f: &Fixture, action: &str) -> Output {
    Command::new("script")
        .args([
            "-qec",
            "exec \"$PHUB_TEST_BINARY\" owner \"$PHUB_TEST_ACTION\"",
            "/dev/null",
        ])
        .current_dir(f.directory.path())
        .env("PHUB_TEST_BINARY", BINARY)
        .env("PHUB_TEST_ACTION", action)
        .env("PERSONAL_HUB_DB_PATH", &f.db)
        .env("PERSONAL_HUB_BIND", "127.0.0.1:0")
        .output()
        .unwrap()
}

pub(crate) fn owner_key(f: &Fixture, action: &str) -> String {
    let output = owner_terminal(f, action);
    assert!(output.status.success(), "owner {action} failed");
    let text = String::from_utf8(output.stdout).unwrap();
    let mut lines = text.lines().filter(|line| line.starts_with("phubk2_"));
    let key = lines.next().expect("terminal returned no access key");
    assert!(lines.next().is_none() && key.len() == 71);
    assert_eq!(text.matches(key).count(), 1);
    assert!(!String::from_utf8_lossy(&output.stderr).contains(key));
    key.to_owned()
}

pub(crate) fn browser_entry(f: &Fixture) -> String {
    let token = "a".repeat(64);
    f.connection().execute("INSERT OR IGNORE INTO browser_entries(token_hash,created_at,expires_at,agent) VALUES(?1,unixepoch(),unixepoch()+600,'test')",[Sha256::digest(token.as_bytes()).as_slice()]).unwrap();
    format!("__Host-phub_entry={token}")
}

pub(crate) fn key_login(
    f: &Fixture,
    s: &Server,
    key: &str,
    client: Option<Value>,
    program: bool,
) -> Response {
    let entry = if program {
        String::new()
    } else {
        format!("Cookie: {}\n", browser_entry(f))
    };
    let h = f.header(
        &format!("login-{}.headers", process::random_hex()),
        &format!(
            "{entry}X-Personal-Hub-Login: 1\nOrigin: http://{}\n",
            s.address
        ),
    );
    let mut body = json!({"auth_key":auth_key(key),"program":program});
    if let Some(c) = client {
        body["client"] = c;
    }
    call(f, s, &h, "POST", "/auth/login", Some(&body))
}

pub(crate) fn program_header(f: &Fixture, response: &Response) -> PathBuf {
    assert_eq!(response.status, 200);
    f.header(
        &format!("program-{}.header", process::random_hex()),
        &format!(
            "Authorization: Bearer {}\n",
            response.body["session_token"].as_str().unwrap()
        ),
    )
}

pub(crate) fn cookie_header(
    f: &Fixture,
    response: &Response,
    csrf: bool,
    client: Option<&Value>,
) -> PathBuf {
    assert_eq!(response.status, 200);
    let cookie = response
        .headers
        .lines()
        .find_map(|l| {
            l.split_once(':')
                .filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
                .map(|(_, v)| v.trim().split(';').next().unwrap())
        })
        .unwrap();
    let mut text = format!("Cookie: {cookie}; {}\n", browser_entry(f));
    if csrf {
        text += &format!(
            "X-Personal-Hub-CSRF: {}\n",
            response.body["csrf"].as_str().unwrap()
        );
    }
    if let Some(c) = client {
        text += &format!(
            "X-Personal-Hub-Client: {}\nX-Personal-Hub-Client-Proof: {}\n",
            c["id"].as_str().unwrap(),
            c["secret"].as_str().unwrap()
        );
    }
    f.header(&format!("cookie-{}.headers", process::random_hex()), &text)
}

pub(crate) fn put(request_id: &str, id: &str, version: i64, description: &str) -> Value {
    json!({"request_id":request_id,"id":id,"base_version":version,"data":{"kind":"project","title":"fixture","description":description,"start_date":null,"end_date":null,"parent_id":null}})
}

pub(crate) fn delete(request_id: &str, id: &str, version: i64) -> Value {
    json!({"request_id":request_id,"id":id,"base_version":version})
}

pub(crate) fn project_request(mut body: Value) -> (&'static str, String, Value) {
    if body["base_version"] == 0 && body.get("data").is_some() {
        return ("POST", "/projects".into(), body);
    }
    let id = body.as_object_mut().unwrap().remove("id").unwrap();
    let method = if body.get("data").is_some() {
        "PUT"
    } else {
        "DELETE"
    };
    (method, format!("/projects/{}", id.as_str().unwrap()), body)
}

pub(crate) fn push(fixture: &Fixture, server: &Server, header: &Path, body: &Value) -> Response {
    let (method, path, body) = project_request(body.clone());
    request(
        fixture,
        &server.address,
        Some(header),
        method,
        &path,
        Some(&body),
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

// Each simulated terminal pins a generation via /auth/context, retains all typed
// snapshots including tombstones, applies pages before ack, and never changes
// generation or resubmits an old queue on a mismatch.
pub(crate) struct Terminal {
    pub(crate) header: PathBuf,
    pub(crate) cursor: i64,
    pub(crate) state: HashMap<(String, String), Value>,
}

impl Terminal {
    pub(crate) fn new(f: &Fixture, s: &Server, header: PathBuf) -> Self {
        let me = call(f, s, &header, "GET", "/auth/context", None);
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
