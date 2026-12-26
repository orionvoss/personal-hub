//! Startup, graceful shutdown, and upload admission contracts.
use super::*;
use std::{ffi::OsString, io::Read, net::TcpStream, os::unix::ffi::OsStringExt};

#[test]
fn inspect_reports_actual_schema_without_upgrading() {
    let f = Fixture::new();
    let db = f.connection();
    db.execute_batch(include_str!("../../../migrations/initial.sql"))
        .unwrap();
    db.pragma_update(None, "application_id", 0x5048_5542)
        .unwrap();
    db.pragma_update(None, "user_version", 30).unwrap();
    let result = f.admin(&["inspect"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(
        String::from_utf8_lossy(&result.stdout)
            .lines()
            .any(|line| line == "database=ok schema=30")
    );
    assert_eq!(f.count("PRAGMA user_version"), 30);
}

fn healthy(f: &Fixture, s: &Server) {
    let r = request(f, &s.address, None, "GET", "/health", None);
    assert_eq!(r.status, 200);
    assert!(
        r.headers
            .to_ascii_lowercase()
            .contains("content-type: application/json\r\n")
    );
    assert!(r.bytes == br#"{"status":"ok"}"#);
    assert_eq!(r.bytes.len(), 15);
}

fn failure(command: Command, expected: &str) {
    let mut timeout = Command::new("timeout");
    timeout
        .arg("10")
        .arg(command.get_program())
        .args(command.get_args());
    timeout.current_dir(command.get_current_dir().unwrap());
    for (key, value) in command.get_envs() {
        if let Some(value) = value {
            timeout.env(key, value);
        } else {
            timeout.env_remove(key);
        }
    }
    let output = timeout.output().unwrap();
    assert_eq!(
        output.status.code(),
        Some(1),
        "startup must fail with exit 1"
    );
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(
        log.contains(expected),
        "missing failure context: {expected}"
    );
    assert!(log.contains("Personal Hub exited with an error"));
    assert!(!log.contains("HTTP server listening"));
}

#[test]
fn startup_defaults_restart_occupied_port_and_relative_paths_use_owned_processes() {
    let mut f = Fixture::new();
    let launch = f.directory.path().join("launch area");
    fs::create_dir(&launch).unwrap();
    f.db = launch.join("data/personal-hub.sqlite3");
    let mut command = f.command();
    command
        .current_dir(&launch)
        .env_remove("PERSONAL_HUB_DB_PATH");
    let mut s = Server::start_command(&f, command);
    assert!(s.address.starts_with("127.0.0.1:"));
    assert!(f.db.is_file());
    assert_eq!(f.count("PRAGMA user_version"), SCHEMA_VERSION);
    for table in ["time_projects", "todos", "events", "calendar_series"] {
        assert_eq!(f.count(&format!("SELECT count(*) FROM {table}")), 0);
    }
    let log = fs::read_to_string(&s.log).unwrap();
    assert!(log.contains(&format!(
        "path={} schema_version={SCHEMA_VERSION}",
        f.db.display()
    )));
    assert!(log.contains("starting Personal Hub"));
    assert!(log.find("database ready").unwrap() < log.find("HTTP server listening").unwrap());
    healthy(&f, &s);
    assert_eq!(
        request(&f, &s.address, None, "GET", "/missing", None).status,
        404
    );
    assert_eq!(
        request(&f, &s.address, None, "POST", "/health", None).status,
        405
    );
    let mut occupied = f.command();
    occupied.env("PERSONAL_HUB_BIND", &s.address);
    failure(
        occupied,
        &format!(
            "cannot bind HTTP listener to {}: Address already in use",
            s.address
        ),
    );
    healthy(&f, &s);
    f.connection()
        .execute(
            "INSERT INTO browser_entries(token_hash,created_at,id,agent,expires_at) VALUES(randomblob(32),1,42,'cross-process fixture',7)",
            [],
        )
        .unwrap();
    let old_pid = s.pid;
    s.stop();
    let mut s = Server::start(&f);
    assert_ne!(old_pid, s.pid);
    assert_eq!(
        f.rows("SELECT id||'|'||agent||'|'||expires_at FROM browser_entries"),
        ["42|cross-process fixture|7"]
    );
    assert!(
        !fs::read_to_string(&s.log)
            .unwrap()
            .contains("database migrations committed")
    );
    healthy(&f, &s);
    s.stop();
    f.db = launch.join("custom data/hub file.sqlite3");
    let mut command = f.command();
    command
        .current_dir(&launch)
        .env("PERSONAL_HUB_DB_PATH", "custom data/hub file.sqlite3")
        .env("PERSONAL_HUB_BIND", "127.0.0.2:0");
    let mut s = Server::start_command(&f, command);
    assert!(s.address.starts_with("127.0.0.2:") && !s.address.ends_with(":0"));
    assert!(f.db.is_file());
    assert!(fs::read_to_string(&s.log).unwrap().contains(&format!(
        "path={} schema_version={SCHEMA_VERSION}",
        f.db.display()
    )));
    assert_eq!(f.count("SELECT count(*) FROM browser_entries"), 0);
    healthy(&f, &s);
    s.stop();
}

#[test]
fn startup_configuration_and_unusable_databases_fail_without_fallback_or_file_changes() {
    let f = Fixture::new();
    for value in [
        OsString::from("localhost:3000"),
        OsString::from_vec(vec![0xff]),
    ] {
        let mut command = f.command();
        command.env("PERSONAL_HUB_BIND", value);
        failure(command, "PERSONAL_HUB_BIND");
        assert!(!f.db.exists());
    }
    for value in [
        OsString::from(""),
        OsString::from(":memory:"),
        OsString::from_vec(vec![0xff]),
    ] {
        let mut command = f.command();
        command.env("PERSONAL_HUB_DB_PATH", value);
        failure(command, "PERSONAL_HUB_DB_PATH");
        assert!(!f.db.exists());
    }
    let blocked = f.directory.path().join("parent is a file");
    fs::write(&blocked, b"retained file").unwrap();
    let mut command = f.command();
    command.env("PERSONAL_HUB_DB_PATH", blocked.join("hub.db"));
    failure(command, &format!("database {}/hub.db:", blocked.display()));
    assert!(fs::read(&blocked).unwrap() == b"retained file");
    let mut command = f.command();
    command.env("PERSONAL_HUB_DB_PATH", f.directory.path());
    failure(command, "not a regular file");
    let corrupt = f.directory.path().join("corrupt.sqlite3");
    fs::write(&corrupt, b"not a SQLite database; retained fixture").unwrap();
    for (path, context) in [
        (corrupt, "not a database"),
        (
            f.directory.path().join("future.sqlite3"),
            "unsupported database version 99",
        ),
        (
            f.directory.path().join("foreign.sqlite3"),
            "unrecognized database identity/schema",
        ),
    ] {
        if context.starts_with("unsupported") {
            Connection::open(&path)
                .unwrap()
                .execute_batch("PRAGMA application_id=1346917698; PRAGMA user_version=99;")
                .unwrap();
        } else if context.starts_with("unrecognized") {
            Connection::open(&path).unwrap().execute_batch("CREATE TABLE unrelated(value TEXT); INSERT INTO unrelated VALUES('retained fixture');").unwrap();
        }
        let bytes = fs::read(&path).unwrap();
        let mut command = f.command();
        command.env("PERSONAL_HUB_DB_PATH", &path);
        failure(command, context);
        assert!(
            fs::read(&path).unwrap() == bytes,
            "failed startup changed its input"
        );
    }
    assert!(!f.directory.path().join("data").exists());
}

#[test]
fn startup_refuses_legacy_db_without_opening_a_service_or_changing_bytes() {
    let f = Fixture::new();
    let c = f.connection();
    c.execute_batch("CREATE TABLE old_fixture(id INTEGER,value TEXT)")
        .unwrap();
    c.execute_batch("PRAGMA application_id=1346917698; PRAGMA user_version=1; INSERT INTO old_fixture(id,value) VALUES(17,'old fixture');").unwrap();
    drop(c);
    let original = fs::read(&f.db).unwrap();
    failure(f.command(), "unsupported database version");
    assert_eq!(fs::read(&f.db).unwrap(), original);
    assert_eq!(f.count("PRAGMA user_version"), 1);
}

#[test]
fn sigterm_bounds_an_admitted_partial_upload_without_writing_blob_data() {
    let f = Fixture::new();
    let actor = f.add("partial-upload");
    let mut server = Server::start(&f);
    let prior = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
        - 305;
    f.connection()
        .execute(
            "UPDATE owner_sessions SET created_at=?1,last_seen=?1",
            [prior],
        )
        .unwrap();
    let mut stream = TcpStream::connect(&server.address).unwrap();
    write!(stream,
        "POST /materials/blobs HTTP/1.1\r\nHost: {}\r\n{}X-Personal-Hub-Sync-Protocol: {SYNC_PROTOCOL}\r\nX-Personal-Hub-Generation: {}\r\nContent-Type: application/octet-stream\r\nContent-Length: 4\r\nConnection: close\r\n\r\nte",
        server.address, fs::read_to_string(&actor).unwrap().replace('\n', "\r\n"), f.generation()
    ).unwrap();
    stream.flush().unwrap();
    let admission_deadline = Instant::now() + Duration::from_secs(2);
    while f.count("SELECT last_seen FROM owner_sessions") == prior {
        assert!(
            Instant::now() < admission_deadline,
            "partial upload was not admitted"
        );
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(server.child.as_ref().unwrap().id(), server.pid);
    assert_eq!(
        fs::read_link(format!("/proc/{}/exe", server.pid)).unwrap(),
        fs::canonicalize(BINARY).unwrap()
    );
    assert!(
        Command::new("kill")
            .args(["-TERM", &server.pid.to_string()])
            .status()
            .unwrap()
            .success()
    );
    let deadline = Instant::now() + Duration::from_secs(12);
    let mut status = None;
    while Instant::now() < deadline {
        status = server.child.as_mut().unwrap().try_wait().unwrap();
        if status.is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    // Close the held request even on the old implementation, so a failing
    // regression cannot leave an intentionally stalled connection behind.
    drop(stream);
    assert!(
        status.is_some(),
        "SIGTERM drain waited indefinitely for a partial body"
    );
    assert!(status.unwrap().success());
    server.child.take();
    assert_eq!(f.count("SELECT count(*) FROM material_blobs"), 0);
    let log = fs::read_to_string(&server.log).unwrap();
    assert!(log.contains("Personal Hub stopped"));
}

#[test]
fn sigterm_drains_service_closes_database_and_preserves_committed_data() {
    let f = Fixture::new();
    let actor = f.add("committed-before-shutdown");
    let mut server = Server::start(&f);
    let mutation = put("before-shutdown", "kept-record", 0, "committed once");
    let receipt = push(&f, &server, &actor, &mutation);
    assert_eq!(receipt.status, 200);
    f.connection()
        .execute(
            "INSERT INTO browser_entries(token_hash,created_at,id,agent,expires_at) VALUES(randomblob(32),1,41,'SIGTERM fixture',7)",
            [],
        )
        .unwrap();
    assert_eq!(
        request(&f, &server.address, None, "GET", "/health", None).status,
        200
    );
    assert_eq!(
        fs::read_link(format!("/proc/{}/exe", server.pid)).unwrap(),
        fs::canonicalize(BINARY).unwrap(),
        "signal only the owned server executable"
    );
    assert_eq!(server.child.as_ref().unwrap().id(), server.pid);
    assert!(
        Command::new("kill")
            .args(["-TERM", &server.pid.to_string()])
            .status()
            .unwrap()
            .success()
    );
    let deadline = Instant::now() + Duration::from_secs(6);
    let status = loop {
        if let Some(status) = server.child.as_mut().unwrap().try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < deadline, "SIGTERM shutdown timed out");
        thread::sleep(Duration::from_millis(20));
    };
    server.child.take();
    assert!(
        status.success(),
        "SIGTERM must complete graceful shutdown: {status}"
    );
    let log = fs::read_to_string(&server.log).unwrap();
    assert!(log.contains("SIGTERM received; shutting down"));
    assert!(log.contains("Personal Hub stopped"));
    assert_eq!(
        f.rows("SELECT agent||'|'||expires_at FROM browser_entries WHERE id=41"),
        ["SIGTERM fixture|7"]
    );
    let mut restarted = Server::start(&f);
    assert_ne!(restarted.pid, server.pid);
    assert_eq!(
        f.count("SELECT expires_at FROM browser_entries WHERE id=41"),
        7
    );
    assert_eq!(push(&f, &restarted, &actor, &mutation).body, receipt.body);
    assert_eq!(f.count("SELECT count(*) FROM time_projects"), 1);
    assert_eq!(f.count("SELECT count(*) FROM project_requests"), 1);
    restarted.stop();
}

#[test]
fn unauthenticated_and_revoked_blob_uploads_are_rejected_before_and_after_admission() {
    let f = Fixture::new();
    let actor = f.add("upload-actor");
    f.connection()
        .execute("UPDATE owner_sessions SET revoked=1", [])
        .unwrap();
    let mut server = Server::start(&f);
    for header in [String::new(), fs::read_to_string(&actor).unwrap()] {
        let mut stream = upload_headers(&server, "/materials/blobs", &header, 1048576);
        assert_unauthorized(&mut stream);
    }
    let generation = f.generation();
    let headers = format!(
        "{}X-Personal-Hub-Sync-Protocol: {SYNC_PROTOCOL}\nX-Personal-Hub-Generation: {generation}\n",
        fs::read_to_string(&actor).unwrap()
    );
    let prior = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
        - 305;
    f.connection()
        .execute(
            "UPDATE owner_sessions SET revoked=0,created_at=?1,last_seen=?1",
            [prior],
        )
        .unwrap();
    let mut stream = upload_headers(&server, "/materials/blobs", &headers, 4);
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while f.count("SELECT last_seen FROM owner_sessions") == prior {
        assert!(
            std::time::Instant::now() < deadline,
            "upload header authentication did not complete"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    // Admission is committed while the request still awaits its body.
    f.connection()
        .execute("UPDATE owner_sessions SET revoked=1", [])
        .unwrap();
    stream.write_all(b"test").unwrap();
    stream.flush().unwrap();
    assert_unauthorized(&mut stream);
    assert_eq!(f.count("SELECT count(*) FROM material_blobs"), 0);
    server.stop();
}

fn upload_headers(server: &Server, path: &str, headers: &str, length: usize) -> TcpStream {
    let mut stream = TcpStream::connect(&server.address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    write!(stream, "POST {path} HTTP/1.1\r\nHost: {}\r\n{}Content-Type: application/octet-stream\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n", server.address, headers.replace('\n', "\r\n")).unwrap();
    stream.flush().unwrap();
    stream
}

fn assert_unauthorized(stream: &mut TcpStream) {
    let mut response = [0; 512];
    let size = stream
        .read(&mut response)
        .expect("authentication rejection must not wait for upload bytes");
    assert!(
        std::str::from_utf8(&response[..size])
            .unwrap()
            .starts_with("HTTP/1.1 401")
    );
}
