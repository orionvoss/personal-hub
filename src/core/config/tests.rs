use super::*;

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
