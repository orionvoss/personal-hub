use super::{
    MAX_MIME_BYTES, ProviderError, RemoteFolder, RemoteMessage, Result,
    hosted::{Credentials, Hosted, blocking},
    mime,
};
use ::imap::types::{Flag, NameAttribute};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::json;
use std::{
    io::{Read, Write},
    net::{TcpStream, ToSocketAddrs},
    time::Duration,
};

trait Stream: Read + Write + Send {}
impl<T: Read + Write + Send> Stream for T {}
type Session = ::imap::Session<Box<dyn Stream>>;

use std::sync::{Arc, Mutex};
type Deadline = Arc<Mutex<std::time::Instant>>;
pub(crate) struct Mailbox {
    inner: Arc<Mutex<(Session, Deadline)>>,
}
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Cursor {
    pub(crate) uid_validity: u32,
    pub(crate) next_uid: u32,
}
impl Cursor {
    pub(crate) fn fresh(&self, previous: Option<&Self>, uid: u32) -> bool {
        previous.is_none_or(|p| p.uid_validity != self.uid_validity || uid >= p.next_uid)
    }
}
fn login_error(e: imap::error::Error) -> ProviderError {
    if let imap::error::Error::No(reason) = &e {
        let reason = reason.to_ascii_lowercase();
        if !reason.contains("[unavailable]")
            && [
                "authenticationfailed",
                "authentication failed",
                "invalid credentials",
                "login failed",
                "incorrect password",
            ]
            .iter()
            .any(|m| reason.contains(m))
        {
            return ProviderError::new("mail_authorization_required");
        }
    }
    unavailable(e)
}
fn revision(validity: u32, uid: u32, flags: &[String]) -> String {
    crate::modules::mail::storage::hash_bytes(
        &serde_json::to_vec(&(validity, uid, flags)).expect("serializable flags"),
    )
}

fn unavailable(_: impl std::fmt::Display) -> ProviderError {
    ProviderError::new("mail_hosted_imap_unavailable")
}

fn folder_name(id: &str) -> Result<String> {
    let name = URL_SAFE_NO_PAD
        .decode(id)
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .ok_or_else(|| ProviderError::new("mail_invalid_folder"))?;
    if name.is_empty() || name.len() > 1024 || name.chars().any(char::is_control) {
        return Err(ProviderError::new("mail_invalid_folder"));
    }
    Ok(name)
}

fn split_id(id: &str) -> Result<(u32, u32, String)> {
    let mut parts = id.splitn(3, ':');
    let validity = parts
        .next()
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|v| *v > 0);
    let uid = parts
        .next()
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|v| *v > 0);
    match (validity, uid, parts.next()) {
        (Some(v), Some(u), Some(f)) => Ok((v, u, folder_name(f)?)),
        _ => Err(ProviderError::new("mail_invalid_remote_id")),
    }
}

impl Hosted {
    fn session(&self, c: &Credentials) -> Result<(Session, Deadline)> {
        let addr = (self.config.imap_host.as_str(), self.config.imap_port)
            .to_socket_addrs()
            .map_err(unavailable)?
            .next()
            .ok_or_else(|| unavailable("address"))?;
        let socket =
            TcpStream::connect_timeout(&addr, Duration::from_secs(10)).map_err(unavailable)?;
        let socket = session_socket(socket, Duration::from_secs(30)).map_err(unavailable)?;
        let deadline = socket.deadline.clone();
        let stream: Box<dyn Stream> = if self.config.imap_tls {
            Box::new(
                native_tls::TlsConnector::new()
                    .map_err(unavailable)?
                    .connect(&self.config.imap_host, socket)
                    .map_err(unavailable)?,
            )
        } else {
            Box::new(socket)
        };
        let mut client = ::imap::Client::new(stream);
        client.read_greeting().map_err(unavailable)?;
        client
            .login(&c.address, &c.password)
            .map(|s| (s, deadline))
            .map_err(|(e, _)| login_error(e))
    }

    pub(crate) async fn authorize(&self, c: Credentials) -> Result<()> {
        if !self.allowed_address(&c.address) {
            return Err(ProviderError::new("mail_hosted_address_not_allowed"));
        }
        let own = self.clone();
        blocking(move || {
            let (mut s, _) = own.session(&c)?;
            s.noop().map_err(unavailable)?;
            let _ = s.logout();
            Ok(())
        })
        .await
    }

    pub(crate) async fn connect(&self, token: &str) -> Result<Mailbox> {
        let c = Self::credentials(token)?;
        let own = self.clone();
        blocking(move || {
            Ok(Mailbox {
                inner: Arc::new(Mutex::new(own.session(&c)?)),
            })
        })
        .await
    }
}
impl Mailbox {
    async fn command<T: Send + 'static>(
        &self,
        op: impl FnOnce(&mut Session) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let inner = self.inner.clone();
        blocking(move || {
            let mut pair = inner.lock().map_err(unavailable)?;
            *pair.1.lock().map_err(unavailable)? =
                std::time::Instant::now() + Duration::from_secs(30);
            op(&mut pair.0)
        })
        .await
    }
    pub(crate) async fn folders(&self) -> Result<Vec<RemoteFolder>> {
        self.command(|s| {
            let names = s.list(Some(""), Some("*")).map_err(unavailable)?;
            let folders = names
                .iter()
                .filter(|n| !n.attributes().contains(&NameAttribute::NoSelect))
                .map(|n| RemoteFolder {
                    id: URL_SAFE_NO_PAD.encode(n.name()),
                    parent_id: None,
                    name: n.name().to_owned(),
                })
                .collect();
            Ok(folders)
        })
        .await
    }
    pub(crate) async fn examine(&self, folder: &str) -> Result<Cursor> {
        let name = folder_name(folder)?;
        self.command(move |s| {
            let mb = s.examine(&name).map_err(unavailable)?;
            Ok(Cursor {
                uid_validity: mb
                    .uid_validity
                    .filter(|v| *v > 0)
                    .ok_or_else(|| unavailable("UIDVALIDITY"))?,
                next_uid: mb
                    .uid_next
                    .filter(|v| *v > 0)
                    .ok_or_else(|| unavailable("UIDNEXT"))?,
            })
        })
        .await
    }
    // Reconcile flags and expunges without reading old bodies. Bound the result by UIDNEXT at EXAMINE.
    pub(crate) async fn inventory(
        &self,
        start: u32,
        end: u32,
        validity: u32,
    ) -> Result<Vec<(u32, String)>> {
        self.command(move |s| {
            let rows = s
                .uid_fetch(format!("{start}:{end}"), "(UID FLAGS)")
                .map_err(unavailable)?;
            Ok(rows
                .iter()
                .filter_map(|r| {
                    let uid = r.uid.filter(|u| (start..=end).contains(u))?;
                    let flags = r
                        .flags()
                        .iter()
                        .map(|f| format!("{f:?}"))
                        .collect::<Vec<_>>();
                    Some((uid, revision(validity, uid, &flags)))
                })
                .collect())
        })
        .await
    }
    pub(crate) async fn logout(&self) {
        let _ = self.command(|s| s.logout().map_err(unavailable)).await;
    }
    pub(crate) async fn message(&self, id: &str) -> Result<RemoteMessage> {
        let id = id.to_owned();
        let (validity, uid, name) = split_id(&id)?;
        self.command(move |s| {
            let size = s
                .uid_fetch(uid.to_string(), "(UID RFC822.SIZE)")
                .map_err(unavailable)?;
            let size = size
                .iter()
                .find(|r| r.uid == Some(uid))
                .and_then(|r| r.size)
                .ok_or_else(|| ProviderError::new("mail_remote_not_found"))?;
            if size as usize > MAX_MIME_BYTES {
                return Err(ProviderError::new("mail_remote_content_too_large"));
            }
            let rows = s
                .uid_fetch(uid.to_string(), "(UID FLAGS INTERNALDATE BODY.PEEK[])")
                .map_err(unavailable)?;
            let row = rows
                .iter()
                .find(|r| r.uid == Some(uid))
                .ok_or_else(|| ProviderError::new("mail_remote_not_found"))?;
            let bytes = row
                .body()
                .ok_or_else(|| ProviderError::new("mail_content_incomplete"))?;
            if bytes.len() > MAX_MIME_BYTES {
                return Err(ProviderError::new("mail_remote_content_too_large"));
            }
            let folder = URL_SAFE_NO_PAD.encode(&name);
            let flags = row
                .flags()
                .iter()
                .map(|f| format!("{f:?}"))
                .collect::<Vec<_>>();
            let mut remote = RemoteMessage {
                id,
                folder_id: folder.clone(),
                folder_ids: vec![folder],
                thread_id: None,
                subject: String::new(),
                from: None,
                to: vec![],
                cc: vec![],
                bcc: vec![],
                reply_to: vec![],
                received_at: row.internal_date().map(|d| d.to_rfc3339()),
                sent_at: None,
                is_read: row.flags().contains(&Flag::Seen),
                is_draft: row.flags().contains(&Flag::Draft),
                remote_revision: Some(revision(validity, uid, &flags)),
                body_text: String::new(),
                body_html: String::new(),
                raw: json!({"uid_validity":validity,"uid":uid,"mailbox":name,"flags":flags}),
                mime: None,
                attachments: vec![],
                content_error: None,
            };
            mime::hydrate(bytes, &mut remote)?;
            Ok(remote)
        })
        .await
    }
}

#[derive(Debug)]
struct DeadlineSocket {
    socket: TcpStream,
    deadline: Deadline,
}

impl DeadlineSocket {
    fn remaining(&self) -> std::io::Result<Duration> {
        self.deadline
            .lock()
            .map_err(|_| std::io::Error::other("deadline poisoned"))?
            .checked_duration_since(std::time::Instant::now())
            .filter(|remaining| !remaining.is_zero())
            .ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "IMAP session deadline exceeded",
                )
            })
    }
}

impl Read for DeadlineSocket {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        self.socket.set_read_timeout(Some(self.remaining()?))?;
        self.socket.read(bytes)
    }
}

impl Write for DeadlineSocket {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.socket.set_write_timeout(Some(self.remaining()?))?;
        self.socket.write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.remaining()?;
        self.socket.flush()
    }
}

fn session_socket(socket: TcpStream, budget: Duration) -> std::io::Result<DeadlineSocket> {
    let deadline = std::time::Instant::now()
        .checked_add(budget)
        .ok_or_else(|| std::io::Error::other("invalid IMAP deadline"))?;
    Ok(DeadlineSocket {
        socket,
        deadline: Arc::new(Mutex::new(deadline)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{net::TcpListener, thread, time::Instant};

    #[test]
    fn imap_login_only_rejections_expire_credentials() {
        use imap::error::Error;
        assert_eq!(
            login_error(Error::No("[AUTHENTICATIONFAILED] bad".into())).code,
            "mail_authorization_required"
        );
        for e in [
            Error::No("[UNAVAILABLE] busy".into()),
            Error::Io(std::io::ErrorKind::TimedOut.into()),
        ] {
            assert_eq!(login_error(e).code, "mail_hosted_imap_unavailable");
        }
    }
    #[test]
    fn mail_imap_session_deadline_stops_a_progressing_peer() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let peer = listener.local_addr().unwrap();
        let writer = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_write_timeout(Some(Duration::from_secs(1)))
                .unwrap();
            for _ in 0..100 {
                if stream.write_all(b"x").is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
        });
        let socket = TcpStream::connect(peer).unwrap();
        let mut stream = session_socket(socket, Duration::from_millis(80)).unwrap();
        let start = Instant::now();
        let result = stream.read_to_end(&mut Vec::new());
        let elapsed = start.elapsed();
        drop(stream);
        writer.join().unwrap();
        assert!(
            matches!(result, Err(ref e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock)),
            "progressing peer outlived total budget: {result:?}, {elapsed:?}"
        );
        assert!(
            elapsed < Duration::from_millis(500),
            "total deadline was reset by network progress: {elapsed:?}"
        );
    }

    #[test]
    fn mail_imap_session_deadline_preserves_completed_exchange() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let peer = listener.local_addr().unwrap();
        let responder = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(1)))
                .unwrap();
            let mut command = [0; 8];
            socket.read_exact(&mut command).unwrap();
            assert_eq!(&command, b"a NOOP\r\n");
            socket.write_all(b"a OK complete\r\n").unwrap();
        });
        let mut socket =
            session_socket(TcpStream::connect(peer).unwrap(), Duration::from_secs(1)).unwrap();
        socket.write_all(b"a NOOP\r\n").unwrap();
        socket.flush().unwrap();
        let mut response = Vec::new();
        socket.read_to_end(&mut response).unwrap();
        assert_eq!(&response, b"a OK complete\r\n");
        responder.join().unwrap();
    }
}
