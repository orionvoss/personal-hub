use std::{
    env,
    ffi::OsStr,
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    sync::OnceLock,
};

const BIND_ENV: &str = "PERSONAL_HUB_BIND";
const DEFAULT_BIND: &str = "127.0.0.1:3000";
const DB_ENV: &str = "PERSONAL_HUB_DB_PATH";
const DEFAULT_DB: &str = "data/personal-hub.sqlite3";
const PROBE_DB_ENV: &str = "PERSONAL_HUB_PROBE_DB_PATH";
pub(crate) const PUBLIC_ORIGIN_ENV: &str = "PERSONAL_HUB_PUBLIC_ORIGIN";
pub(crate) const AGENT_ORIGIN_ENV: &str = "PERSONAL_HUB_AGENT_ORIGIN";

static PROCESS_ORIGINS: OnceLock<Origins> = OnceLock::new();

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ParsedOrigin {
    origin: String,
    authority: String,
}

impl ParsedOrigin {
    fn from_url(url: &reqwest::Url) -> Option<Self> {
        let host = url.host_str()?;
        let authority = match url.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.to_owned(),
        };
        Some(Self {
            origin: url.origin().ascii_serialization(),
            authority,
        })
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.origin
    }

    pub(crate) fn authority(&self) -> &str {
        &self.authority
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Origins {
    pub(crate) public: Option<ParsedOrigin>,
    pub(crate) agent: Option<ParsedOrigin>,
    pub(crate) agent_bind: Option<std::net::SocketAddrV4>,
}

impl Origins {
    pub(crate) fn parse(public_raw: Option<&str>, agent_raw: Option<&str>) -> Result<Self, String> {
        let public = match public_raw {
            Some(raw) => Some(parse_public_origin(raw)?),
            None => None,
        };
        #[cfg(target_os = "linux")]
        if let Some(addr) = agent_raw.and_then(probe_core::private_agent_addr) {
            let agent = ParsedOrigin {
                origin: format!("http://{addr}"),
                authority: addr.to_string(),
            };
            return Ok(Self {
                public,
                agent: Some(agent),
                agent_bind: Some(addr),
            });
        }
        let agent = agent_raw
            .and_then(parse_trusted_agent_origin)
            .filter(|agent| public.as_ref().map(ParsedOrigin::as_str) != Some(agent.as_str()));
        Ok(Self {
            public,
            agent,
            agent_bind: None,
        })
    }

    pub(crate) fn from_env() -> Result<Self, String> {
        let public = match env::var_os(PUBLIC_ORIGIN_ENV) {
            Some(val) => Some(
                val.to_str()
                    .ok_or("invalid PERSONAL_HUB_PUBLIC_ORIGIN")?
                    .to_owned(),
            ),
            None => None,
        };
        let agent = env::var_os(AGENT_ORIGIN_ENV).and_then(|val| val.to_str().map(str::to_owned));
        Self::parse(public.as_deref(), agent.as_deref())
    }

    pub(crate) fn host_matches(expected: &ParsedOrigin, host_header: &str) -> bool {
        if host_header.contains(['@', '/', '\\', ' ', '\t']) {
            return false;
        }
        host_header.eq_ignore_ascii_case(expected.authority())
    }
}

pub(crate) fn origins() -> &'static Origins {
    PROCESS_ORIGINS.get_or_init(|| {
        Origins::from_env().unwrap_or_else(|error| {
            tracing::warn!(error = %error, "invalid origin environment configuration");
            Origins::default()
        })
    })
}

pub(crate) fn parse_public_origin(raw: &str) -> Result<ParsedOrigin, String> {
    let url = reqwest::Url::parse(raw).map_err(|_| "invalid PERSONAL_HUB_PUBLIC_ORIGIN")?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
        || raw != url.origin().ascii_serialization()
    {
        return Err(
            "PERSONAL_HUB_PUBLIC_ORIGIN must be an exact HTTPS origin without path or credentials"
                .into(),
        );
    }
    ParsedOrigin::from_url(&url).ok_or_else(|| "invalid PERSONAL_HUB_PUBLIC_ORIGIN".into())
}

pub(crate) fn parse_trusted_agent_origin(raw: &str) -> Option<ParsedOrigin> {
    let host_port = raw.strip_prefix("https://")?;
    let authority = host_port.strip_suffix('/').unwrap_or(host_port);
    if authority.contains(['/', '@', '\\'])
        || raw.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }
    let url = reqwest::Url::parse(raw).ok()?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.path() != "/"
    {
        return None;
    }
    let host = url
        .host_str()?
        .trim_matches(['[', ']'])
        .trim_end_matches('.');
    match host.parse::<IpAddr>() {
        Ok(ip) if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() => return None,
        Ok(IpAddr::V4(ip)) if ip.is_private() || ip.is_link_local() => return None,
        Ok(IpAddr::V6(ip))
            if ip.to_ipv4_mapped().is_some()
                || ip.is_unicast_link_local()
                || ip.is_unique_local() =>
        {
            return None;
        }
        Err(_)
            if !host.contains('.')
                || host.ends_with(".localhost")
                || !host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-') =>
        {
            return None;
        }
        _ => {}
    }
    ParsedOrigin::from_url(&url)
}

#[derive(Debug)]
pub(crate) struct Config {
    pub(crate) bind: SocketAddr,
    pub(crate) db_path: PathBuf,
    pub(crate) probe_db_path: PathBuf,
}

impl Config {
    pub(crate) fn from_env() -> Result<Self, String> {
        let bind = Self::parse_bind(env::var_os(BIND_ENV).as_deref())?;
        // This stage supplies a loopback backend. Public TLS termination is a
        // separately configured ingress, never inferred from forwarded headers.
        if !bind.ip().is_loopback() {
            return Err("owner access requires a loopback backend; configure an explicit TLS ingress before external deployment".into());
        }
        let origins = Origins::from_env()?;
        let _ = PROCESS_ORIGINS.set(origins);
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
        Ok(Self {
            bind,
            db_path,
            probe_db_path,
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
    fn default_listener() {
        assert_eq!(
            Config::parse_bind(None).unwrap(),
            "127.0.0.1:3000".parse().unwrap()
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

    #[test]
    fn parses_public_and_agent_origins_without_fixed_slices() {
        let local = parse_public_origin("https://localhost:8443").unwrap();
        assert_eq!(local.as_str(), "https://localhost:8443");
        assert_eq!(local.authority(), "localhost:8443");
        assert!(Origins::host_matches(&local, "LOCALHOST:8443"));
        assert!(!Origins::host_matches(&local, "user@localhost:8443"));
        assert!(!Origins::host_matches(&local, "localhost:443"));

        let v6 = parse_public_origin("https://[::1]:8443").unwrap();
        assert_eq!(v6.authority(), "[::1]:8443");
        assert!(Origins::host_matches(&v6, "[::1]:8443"));

        for invalid in [
            "http://public.example",
            "https://127.0.0.1",
            "https://localhost",
            "https://[::1]",
            "https://[::ffff:127.0.0.1]",
            "https://user@hub.example",
            "https://@hub.example",
            "https://hub.example/..",
            "https://hub.example/#frag",
            "https://hub.example/path",
            "https://hub.example?x=1",
            "https://bad'host.example",
        ] {
            assert!(parse_trusted_agent_origin(invalid).is_none(), "{invalid}");
        }
        assert_eq!(
            parse_trusted_agent_origin("https://agent.example:443/")
                .as_ref()
                .map(ParsedOrigin::as_str),
            Some("https://agent.example")
        );
        let parsed =
            Origins::parse(Some("https://hub.example"), Some("https://hub.example")).unwrap();
        assert!(parsed.agent.is_none());
        let parsed =
            Origins::parse(Some("https://hub.example"), Some("https://agent.example")).unwrap();
        assert_eq!(parsed.agent.as_ref().unwrap().authority(), "agent.example");
        let parsed = Origins::parse(
            Some("https://hub.example"),
            Some("https://hub.example/extra"),
        )
        .unwrap();
        assert!(parsed.agent.is_none());
    }
}
