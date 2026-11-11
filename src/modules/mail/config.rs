use super::providers::{ProviderError, Result};
use reqwest::Url;
use std::{env, path::PathBuf, time::Duration};
#[derive(Clone)]
pub(crate) struct GraphConfig {
    pub(crate) base: Url,
    pub(crate) auth_origin: Url,
    pub(crate) tenant: String,
    pub(crate) client_id: String,
    pub(crate) client_secret: String,
    pub(crate) redirect_uri: String,
}
#[derive(Clone)]
pub(crate) struct GmailConfig {
    pub(crate) base: Url,
    pub(crate) auth_origin: Url,
    pub(crate) token_origin: Url,
    pub(crate) client_id: String,
    pub(crate) client_secret: String,
    pub(crate) redirect_uri: String,
}
#[derive(Clone)]
pub(crate) struct HostedConfig {
    pub(crate) webapi_base: Url,
    pub(crate) imap_host: String,
    pub(crate) imap_port: u16,
    pub(crate) imap_tls: bool,
    pub(crate) binary: PathBuf,
    pub(crate) config_file: PathBuf,
    pub(crate) domains: Vec<String>,
}
#[derive(Clone)]
pub(crate) struct Config {
    pub(crate) key_file: Option<PathBuf>,
    pub(crate) graph: Option<GraphConfig>,
    pub(crate) gmail: Option<GmailConfig>,
    pub(crate) hosted: Option<HostedConfig>,
    pub(crate) cloud_origins: Vec<Url>,
    pub(crate) attachment_origins: Vec<Url>,
    pub(crate) attachment_base: Option<Url>,
    pub(crate) allow_loopback_http: bool,
}
fn setting(key: &str) -> Option<String> {
    env::var(key).ok().filter(|v| !v.is_empty())
}
pub(crate) fn checked_url(raw: &str, allow_http: bool, origin_only: bool) -> Result<Url> {
    let url = Url::parse(raw).map_err(|_| ProviderError::new("mail_invalid_configuration"))?;
    let loopback = url
        .host_str()
        .and_then(|s| s.trim_matches(['[', ']']).parse::<std::net::IpAddr>().ok())
        .is_some_and(|ip| ip.is_loopback());
    if !url.username().is_empty()
        || url.password().is_some()
        || url.host_str().is_none()
        || url.fragment().is_some()
        || url.query().is_some()
        || !(url.scheme() == "https"
            || (allow_http && url.scheme() == "http" && loopback && url.port().is_some()))
        || (origin_only && url.path() != "/")
    {
        return Err(ProviderError::new("mail_invalid_configuration"));
    }
    Ok(url)
}
impl Config {
    pub(crate) fn load() -> Result<Self> {
        let allow_loopback_http =
            setting("PERSONAL_HUB_MAIL_ALLOW_LOOPBACK_HTTP").as_deref() == Some("1");
        let origins = |key| -> Result<Vec<Url>> {
            setting(key)
                .unwrap_or_default()
                .split(',')
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(|v| checked_url(v, allow_loopback_http, true))
                .collect()
        };
        let graph = if let Some(client_id) = setting("PERSONAL_HUB_MAIL_GRAPH_CLIENT_ID") {
            let client_secret = setting("PERSONAL_HUB_MAIL_GRAPH_CLIENT_SECRET")
                .ok_or_else(|| ProviderError::new("mail_graph_configuration_incomplete"))?;
            let redirect_uri = setting("PERSONAL_HUB_MAIL_GRAPH_REDIRECT_URI")
                .ok_or_else(|| ProviderError::new("mail_graph_configuration_incomplete"))?;
            if checked_url(&redirect_uri, allow_loopback_http, false)?.path()
                != "/mail/oauth/callback"
            {
                return Err(ProviderError::new("mail_invalid_configuration"));
            }
            let tenant =
                setting("PERSONAL_HUB_MAIL_GRAPH_TENANT").unwrap_or_else(|| "common".into());
            if tenant.is_empty()
                || tenant.len() > 128
                || !tenant
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                || client_id.len() > 256
                || client_secret.len() > 16384
            {
                return Err(ProviderError::new("mail_invalid_configuration"));
            }
            let base = checked_url(
                &setting("PERSONAL_HUB_MAIL_GRAPH_BASE")
                    .unwrap_or_else(|| "https://graph.microsoft.com/v1.0".into()),
                allow_loopback_http,
                false,
            )?;
            let auth_origin = checked_url(
                &setting("PERSONAL_HUB_MAIL_GRAPH_AUTH_ORIGIN")
                    .unwrap_or_else(|| "https://login.microsoftonline.com".into()),
                allow_loopback_http,
                true,
            )?;
            if base.path().trim_end_matches('/') != "/v1.0"
                || (base.as_str().trim_end_matches('/') != "https://graph.microsoft.com/v1.0"
                    && !(allow_loopback_http && base.scheme() == "http"))
                || (auth_origin.as_str() != "https://login.microsoftonline.com/"
                    && !(allow_loopback_http && auth_origin.scheme() == "http"))
            {
                return Err(ProviderError::new("mail_invalid_configuration"));
            }
            Some(GraphConfig {
                base,
                auth_origin,
                tenant,
                client_id,
                client_secret,
                redirect_uri,
            })
        } else {
            None
        };
        let hosted = if let Some(raw) = setting("PERSONAL_HUB_MAIL_HOSTED_WEBAPI_BASE") {
            // Cleartext is restricted to literal loopback; public Mox endpoints require TLS.
            let webapi_base = checked_url(&raw, true, false)?;
            let imap_host =
                setting("PERSONAL_HUB_MAIL_HOSTED_IMAP_HOST").unwrap_or_else(|| "127.0.0.1".into());
            let imap_port = setting("PERSONAL_HUB_MAIL_HOSTED_IMAP_PORT")
                .unwrap_or_else(|| "1143".into())
                .parse::<u16>()
                .map_err(|_| ProviderError::new("mail_invalid_configuration"))?;
            let imap_tls = match setting("PERSONAL_HUB_MAIL_HOSTED_IMAP_TLS").as_deref() {
                None | Some("0") => false,
                Some("1") => true,
                _ => return Err(ProviderError::new("mail_invalid_configuration")),
            };
            let binary = PathBuf::from(
                setting("PERSONAL_HUB_MAIL_HOSTED_BINARY")
                    .ok_or_else(|| ProviderError::new("mail_hosted_configuration_incomplete"))?,
            );
            let config_file = PathBuf::from(
                setting("PERSONAL_HUB_MAIL_HOSTED_CONFIG_FILE")
                    .ok_or_else(|| ProviderError::new("mail_hosted_configuration_incomplete"))?,
            );
            let domains: Vec<String> = setting("PERSONAL_HUB_MAIL_HOSTED_DOMAINS")
                .unwrap_or_default()
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_ascii_lowercase)
                .collect();
            if imap_host.is_empty()
                || imap_host.len() > 253
                || imap_host.chars().any(char::is_control)
                || imap_port == 0
                || (!imap_tls
                    && !imap_host
                        .parse::<std::net::IpAddr>()
                        .is_ok_and(|a| a.is_loopback()))
                || !binary.is_absolute()
                || !config_file.is_absolute()
                || domains.is_empty()
                || domains.len() > 20
                || domains.iter().any(|d| {
                    d.len() > 253
                        || !d.contains('.')
                        || d.split('.').any(|l| {
                            l.is_empty()
                                || l.len() > 63
                                || l.starts_with('-')
                                || l.ends_with('-')
                                || !l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                        })
                })
            {
                return Err(ProviderError::new("mail_invalid_configuration"));
            }
            Some(HostedConfig {
                webapi_base,
                imap_host,
                imap_port,
                imap_tls,
                binary,
                config_file,
                domains,
            })
        } else {
            None
        };
        let key_file = setting("PERSONAL_HUB_MAIL_KEY_FILE").map(PathBuf::from);
        let gmail = if let Some(client_id) = setting("PERSONAL_HUB_MAIL_GMAIL_CLIENT_ID") {
            let client_secret = setting("PERSONAL_HUB_MAIL_GMAIL_CLIENT_SECRET")
                .ok_or_else(|| ProviderError::new("mail_gmail_configuration_incomplete"))?;
            let redirect_uri = setting("PERSONAL_HUB_MAIL_GMAIL_REDIRECT_URI")
                .ok_or_else(|| ProviderError::new("mail_gmail_configuration_incomplete"))?;
            if client_id.len() > 256
                || client_secret.len() > 16384
                || checked_url(&redirect_uri, allow_loopback_http, false)?.path()
                    != "/mail/oauth/callback"
            {
                return Err(ProviderError::new("mail_invalid_configuration"));
            }
            let endpoint = |key: &str, official: &str, origin_only: bool| -> Result<Url> {
                let value = checked_url(
                    &setting(key).unwrap_or_else(|| official.into()),
                    allow_loopback_http,
                    origin_only,
                )?;
                if value.as_str().trim_end_matches('/') != official.trim_end_matches('/')
                    && !(allow_loopback_http && value.scheme() == "http")
                {
                    return Err(ProviderError::new("mail_invalid_configuration"));
                }
                Ok(value)
            };
            let base = endpoint(
                "PERSONAL_HUB_MAIL_GMAIL_BASE",
                "https://gmail.googleapis.com/gmail/v1",
                false,
            )?;
            if base.path().trim_end_matches('/') != "/gmail/v1" {
                return Err(ProviderError::new("mail_invalid_configuration"));
            }
            Some(GmailConfig {
                base,
                auth_origin: endpoint(
                    "PERSONAL_HUB_MAIL_GMAIL_AUTH_ORIGIN",
                    "https://accounts.google.com",
                    true,
                )?,
                token_origin: endpoint(
                    "PERSONAL_HUB_MAIL_GMAIL_TOKEN_ORIGIN",
                    "https://oauth2.googleapis.com",
                    true,
                )?,
                client_id,
                client_secret,
                redirect_uri,
            })
        } else {
            None
        };
        if key_file.as_ref().is_some_and(|p| !p.is_absolute()) {
            return Err(ProviderError::new("mail_invalid_configuration"));
        }
        let cloud_origins = origins("PERSONAL_HUB_MAIL_CLOUD_ORIGINS")?;
        let attachment_origins = origins("PERSONAL_HUB_MAIL_CLOUD_ATTACHMENT_ORIGINS")?;
        let attachment_base = setting("PERSONAL_HUB_MAIL_CLOUD_ATTACHMENT_BASE")
            .map(|v| checked_url(&v, allow_loopback_http, false))
            .transpose()?;
        if attachment_base.as_ref().is_some_and(|base| {
            !cloud_origins
                .iter()
                .chain(&attachment_origins)
                .any(|origin| origin.origin() == base.origin())
        }) {
            return Err(ProviderError::new("mail_attachment_origin_not_allowed"));
        }
        Ok(Self {
            key_file,
            graph,
            gmail,
            hosted,
            cloud_origins,
            attachment_origins,
            attachment_base,
            allow_loopback_http,
        })
    }
    pub(crate) fn client(&self) -> Result<reqwest::Client> {
        reqwest::Client::builder()
            .tls_backend_native()
            .tls_version_min(reqwest::tls::Version::TLS_1_2)
            .https_only(!self.allow_loopback_http)
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|_| ProviderError::new("mail_http_unavailable"))
    }
}
