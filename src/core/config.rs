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
pub(crate) struct Config {
    pub(crate) bind: SocketAddr,
    pub(crate) db_path: PathBuf,
}

impl Config {
    pub(crate) fn from_env() -> Result<Self, String> {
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
mod tests;
