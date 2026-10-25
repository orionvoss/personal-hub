use super::*;

#[test]
fn defaults_to_loopback_port_3000() {
    assert_eq!(
        Config::parse_bind(None).unwrap(),
        "127.0.0.1:3000".parse::<SocketAddr>().unwrap()
    );
}

#[test]
fn accepts_custom_ipv4_address() {
    assert_eq!(
        Config::parse_bind(Some(OsStr::new("127.0.0.2:3100"))).unwrap(),
        "127.0.0.2:3100".parse().unwrap()
    );
}

#[test]
fn accepts_bracketed_ipv6_address() {
    assert_eq!(
        Config::parse_bind(Some(OsStr::new("[::1]:3100"))).unwrap(),
        "[::1]:3100".parse().unwrap()
    );
}

#[test]
fn accepts_port_zero_for_an_os_assigned_port() {
    assert_eq!(
        Config::parse_bind(Some(OsStr::new("127.0.0.1:0")))
            .unwrap()
            .port(),
        0
    );
}

#[test]
fn rejects_invalid_addresses_instead_of_falling_back() {
    for value in [
        "",
        " ",
        "localhost:3000",
        "127.0.0.1",
        "127.0.0.1:65536",
        "127.0.0.1:-1",
        "http://127.0.0.1:3000",
        "::1:3000",
        "127.0.0.1:3000 ",
    ] {
        let error = Config::parse_bind(Some(OsStr::new(value))).unwrap_err();
        assert!(error.contains(BIND_ENV), "{value:?}: {error}");
        assert!(error.contains("IP address and port"), "{value:?}: {error}");
    }
}

#[test]
fn rejects_non_unicode_environment_values() {
    use std::os::unix::ffi::OsStrExt;
    let value = Some(OsStr::from_bytes(b"\xff"));
    assert!(Config::parse_bind(value).unwrap_err().contains(BIND_ENV));
    assert!(
        Config::parse_db_path(value, Path::new("/unused"))
            .unwrap_err()
            .contains(DB_ENV)
    );
}

#[test]
fn resolves_default_database_against_launch_working_directory() {
    assert_eq!(
        Config::parse_db_path(None, Path::new("/launch")).unwrap(),
        Path::new("/launch/data/personal-hub.sqlite3")
    );
}

#[test]
fn preserves_absolute_relative_and_spaced_database_paths() {
    for (value, expected) in [
        ("local data/hub.sqlite3", "/launch/local data/hub.sqlite3"),
        ("/tmp/custom data/hub.db", "/tmp/custom data/hub.db"),
        (" hub.sqlite3 ", "/launch/ hub.sqlite3 "),
    ] {
        assert_eq!(
            Config::parse_db_path(Some(OsStr::new(value)), Path::new("/launch")).unwrap(),
            Path::new(expected)
        );
    }
}

#[test]
fn rejects_empty_memory_uri_and_directory_database_settings() {
    for value in [
        "",
        " \t",
        ":memory:",
        "file:hub.db",
        "file::memory:?cache=shared",
        "/tmp/bad\0name",
        ".",
        "..",
        "/",
        "directory/",
    ] {
        assert!(
            Config::parse_db_path(Some(OsStr::new(value)), Path::new("/unused"))
                .unwrap_err()
                .contains(DB_ENV),
            "{value:?}"
        );
    }
}
