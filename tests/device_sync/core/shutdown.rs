use super::*;
use std::net::TcpStream;

#[test]
fn sigterm_bounds_an_admitted_partial_upload_without_writing_blob_data() {
    let f = Fixture::new();
    let actor = f.add("partial-upload");
    let mut server = Server::start(&f);
    let prior = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
        - 5;
    f.connection()
        .execute(
            "UPDATE owner_sessions SET created_at=?1,last_seen=?1",
            [prior],
        )
        .unwrap();
    let mut stream = TcpStream::connect(&server.address).unwrap();
    write!(stream,
        "POST /mail/blobs HTTP/1.1\r\nHost: {}\r\n{}X-Personal-Hub-Sync-Protocol: {SYNC_PROTOCOL}\r\nX-Personal-Hub-Generation: {}\r\nContent-Type: application/octet-stream\r\nContent-Length: 4\r\nConnection: close\r\n\r\nte",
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
    assert_eq!(f.count("SELECT count(*) FROM mail_blobs"), 0);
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
            "INSERT INTO _storage_probe(id,value,revision) VALUES(41,'SIGTERM fixture',7)",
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
        f.rows("SELECT value||'|'||revision FROM _storage_probe WHERE id=41"),
        ["SIGTERM fixture|7"]
    );
    let mut restarted = Server::start(&f);
    assert_ne!(restarted.pid, server.pid);
    assert_eq!(
        f.count("SELECT revision FROM _storage_probe WHERE id=41"),
        7
    );
    assert_eq!(push(&f, &restarted, &actor, &mutation).body, receipt.body);
    assert_eq!(f.count("SELECT count(*) FROM sync_records"), 1);
    assert_eq!(f.count("SELECT count(*) FROM sync_requests"), 1);
    restarted.stop();
}
