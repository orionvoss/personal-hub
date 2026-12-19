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
const PROBE_DB_ENV: &str = "PERSONAL_HUB_PROBE_DB_PATH";
const PROBE_KEY_ENV: &str = "PERSONAL_HUB_PROBE_KEY_FILE";

#[derive(Debug)]
pub(crate) struct Config {
    pub(crate) bind: SocketAddr,
    pub(crate) db_path: PathBuf,
    pub(crate) probe_db_path: PathBuf,
    pub(crate) probe_key_file: Option<PathBuf>,
}

impl Config {
    pub(crate) fn from_env() -> Result<Self, String> {
        let bind = Self::parse_bind(env::var_os(BIND_ENV).as_deref())?;
        // This stage supplies a loopback backend. Public TLS termination is a
        // separately configured ingress, never inferred from forwarded headers.
        if !bind.ip().is_loopback() {
            return Err("owner access requires a loopback backend; configure an explicit TLS ingress before external deployment".into());
        }
        if let Some(origin) = env::var_os("PERSONAL_HUB_PUBLIC_ORIGIN") {
            let origin = origin
                .to_str()
                .ok_or("invalid PERSONAL_HUB_PUBLIC_ORIGIN")?;
            let url =
                reqwest::Url::parse(origin).map_err(|_| "invalid PERSONAL_HUB_PUBLIC_ORIGIN")?;
            if url.scheme() != "https"
                || url.host_str().is_none()
                || !url.username().is_empty()
                || url.password().is_some()
                || url.path() != "/"
                || url.query().is_some()
                || url.fragment().is_some()
                || origin != url.origin().ascii_serialization()
            {
                return Err("PERSONAL_HUB_PUBLIC_ORIGIN must be an exact HTTPS origin without path or credentials".into());
            }
        }
        let working_dir = env::current_dir()
            .map_err(|error| format!("cannot resolve working directory for {DB_ENV}: {error}"))?;
        let db_path = Self::parse_db_path(env::var_os(DB_ENV).as_deref(), &working_dir)?;
        let probe_db_path = match env::var_os(PROBE_DB_ENV) {
            Some(val) => Self::parse_named_db_path(PROBE_DB_ENV, &val, &working_dir)?,
            None => db_path
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .join("probe.sqlite3"),
        };
        let probe_key_file = match env::var_os(PROBE_KEY_ENV) {
            Some(val) => Some(Self::parse_named_db_path(
                PROBE_KEY_ENV,
                &val,
                &working_dir,
            )?),
            None => None,
        };
        Ok(Self {
            bind,
            db_path,
            probe_db_path,
            probe_key_file,
        })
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
            None => OsStr::new(DEFAULT_DB),
            Some(value) => value,
        };
        Self::parse_named_db_path(DB_ENV, value, working_dir)
    }

    fn parse_named_db_path(
        env_name: &str,
        value: &OsStr,
        working_dir: &Path,
    ) -> Result<PathBuf, String> {
        let value = value
            .to_str()
            .ok_or_else(|| format!("{env_name} must contain valid Unicode"))?;
        if value.trim().is_empty()
            || value.contains('\0')
            || value == ":memory:"
            || value.starts_with("file:")
        {
            return Err(format!(
                "{env_name} must be a non-empty filesystem path; SQLite URIs and memory databases are not supported"
            ));
        }
        let path = Path::new(value);
        if path.file_name().is_none() || value.ends_with('/') {
            return Err(format!(
                "{env_name} must name a database file, not a directory"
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
}
