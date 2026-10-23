use std::{
    env,
    ffi::OsStr,
    net::SocketAddr,
    path::{Path, PathBuf},
};

const BIND_ENV: &str = "PERSONAL_HUB_BIND";
const DEFAULT_BIND: &str = "127.0.0.1:3000";
const DB_ENV: &str = "PERSONAL_HUB_DB_PATH";
const DEFAULT_DB: &str = "data/personal-hub.sqlite3";

#[derive(Debug)]
pub struct Config {
    pub bind: SocketAddr,
    pub db_path: PathBuf,
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        let bind = Self::parse_bind(env::var_os(BIND_ENV).as_deref())?;
        let working_dir = env::current_dir()
            .map_err(|error| format!("cannot resolve working directory for {DB_ENV}: {error}"))?;
        let db_path = Self::parse_db_path(env::var_os(DB_ENV).as_deref(), &working_dir)?;
        Ok(Self { bind, db_path })
    }

    // Pure parsers avoid global environment or working-directory mutation in tests.
    fn parse_bind(value: Option<&OsStr>) -> Result<SocketAddr, String> {
        let value = match value {
            None => DEFAULT_BIND,
            Some(value) => value
                .to_str()
                .ok_or_else(|| format!("{BIND_ENV} must contain valid Unicode"))?,
        };

        value.parse().map_err(|error| {
            format!(
                "{BIND_ENV} must be an IP address and port, e.g. 127.0.0.1:3000 or [::1]:3000: {error}"
            )
        })
    }

    fn parse_db_path(value: Option<&OsStr>, working_dir: &Path) -> Result<PathBuf, String> {
        let value = match value {
            None => DEFAULT_DB,
            Some(value) => value
                .to_str()
                .ok_or_else(|| format!("{DB_ENV} must contain valid Unicode"))?,
        };
        if value.trim().is_empty()
            || value.contains('\0')
            || value == ":memory:"
            || value.starts_with("file:")
        {
            return Err(format!(
                "{DB_ENV} must be a non-empty filesystem path; SQLite URIs and memory databases are not supported"
            ));
        }
        let path = Path::new(value);
        if path.file_name().is_none() || value.ends_with('/') {
            return Err(format!(
                "{DB_ENV} must name a database file, not a directory"
            ));
        }
        Ok(if path.is_absolute() {
            path.to_owned()
        } else {
            working_dir.join(path)
        })
    }
}

#[cfg(test)]
mod tests {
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
}
