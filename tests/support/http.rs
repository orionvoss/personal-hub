//! Curl requests pin each simulated device generation once; bodies stay private.
use super::*;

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
            let me = request_text(fixture, address, Some(header), "GET", "/devices/me", None);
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
