use super::*;
use std::{io::Read, net::TcpStream};

#[test]
fn unauthenticated_blob_uploads_are_rejected_before_reading_the_body() {
    let f = Fixture::new();
    let revoked = f.add("revoked-upload");
    f.connection()
        .execute("UPDATE owner_sessions SET revoked=1", [])
        .unwrap();
    let mut server = Server::start(&f);
    for path in ["/materials/blobs", "/mail/blobs"] {
        for header in [String::new(), fs::read_to_string(&revoked).unwrap()] {
            let mut stream = upload_headers(&server, path, &header, 1048576);
            assert_unauthorized(&mut stream);
        }
    }
    assert_eq!(f.count("SELECT count(*) FROM material_blobs"), 0);
    assert_eq!(f.count("SELECT count(*) FROM mail_blobs"), 0);
    server.stop();
}

#[test]
fn blob_upload_rechecks_revocation_after_reading_the_body() {
    for path in ["/materials/blobs", "/mail/blobs"] {
        let f = Fixture::new();
        let actor = f.add("upload-actor");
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
        let headers = format!(
            "{}X-Personal-Hub-Sync-Protocol: 15\nX-Personal-Hub-Generation: {}\n",
            fs::read_to_string(&actor).unwrap(),
            f.generation()
        );
        let mut stream = upload_headers(&server, path, &headers, 4);
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while f.count("SELECT last_seen FROM owner_sessions") == prior {
            assert!(
                std::time::Instant::now() < deadline,
                "upload header authentication did not complete"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        // Admission is committed while the request still awaits its body.
        f.connection()
            .execute("UPDATE owner_sessions SET revoked=1", [])
            .unwrap();
        stream.write_all(b"test").unwrap();
        stream.flush().unwrap();
        assert_unauthorized(&mut stream);
        assert_eq!(f.count("SELECT count(*) FROM material_blobs"), 0);
        assert_eq!(f.count("SELECT count(*) FROM mail_blobs"), 0);
        server.stop();
    }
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
