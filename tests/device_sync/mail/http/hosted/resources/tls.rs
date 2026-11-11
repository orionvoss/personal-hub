//! Actual Caddy with fixture-only certificates, no ACME or system trust changes.
use super::*;

pub(super) struct Proxy {
    child: std::process::Child,
    port: u16,
    cert: PathBuf,
}
impl Proxy {
    pub(super) fn start(f: &Fixture, s: &Server) -> Self {
        let binary =
            PathBuf::from(std::env::var("PHUB_TEST_CADDY").expect("isolated Caddy binary"));
        assert!(binary.is_absolute() && binary.is_file());
        let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = socket.local_addr().unwrap().port();
        drop(socket);
        let runtime = runtime();
        let dir = runtime.parent().unwrap();
        let cert = dir.join("localhost.crt");
        let key = dir.join("localhost.key");
        let config = f.directory.path().join("Caddyfile");
        fs::write(&config,format!("{{\n admin off\n auto_https off\n}}\nhttps://localhost:{port} {{\n bind 127.0.0.1\n tls {} {}\n reverse_proxy {}\n}}\n",cert.display(),key.display(),s.address)).unwrap();
        let child = Command::new(binary)
            .arg("run")
            .arg("--config")
            .arg(config)
            .arg("--adapter")
            .arg("caddyfile")
            .current_dir(f.directory.path())
            .env("XDG_CONFIG_HOME", f.directory.path().join("caddy-config"))
            .env("XDG_DATA_HOME", f.directory.path().join("caddy-data"))
            .stdout(Stdio::null())
            .stderr(File::create(f.directory.path().join("caddy.log")).unwrap())
            .spawn()
            .unwrap();
        let mut proxy = Self { child, port, cert };
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            assert!(
                proxy.child.try_wait().unwrap().is_none(),
                "isolated Caddy exited"
            );
            let response = proxy.curl("/health").output().unwrap();
            if response.status.success() {
                break;
            }
            assert!(Instant::now() < deadline, "isolated TLS proxy not ready");
            thread::sleep(Duration::from_millis(100));
        }
        proxy
    }
    fn curl(&self, path: &str) -> Command {
        let mut cmd = Command::new("curl");
        cmd.args([
            "--noproxy",
            "*",
            "--silent",
            "--show-error",
            "--fail",
            "--max-time",
            "30",
            "--cacert",
        ])
        .arg(&self.cert)
        .arg("--resolve")
        .arg(format!("localhost:{}:127.0.0.1", self.port))
        .arg(format!("https://localhost:{}{path}", self.port));
        cmd
    }
    pub(super) fn verify_blob(&self, f: &Fixture, h: &Path, hash: &str) {
        let output = NamedTempFile::new_in(f.directory.path()).unwrap();
        let generation = f.generations.lock().unwrap().get(h).unwrap().clone();
        let result = self
            .curl(&format!("/mail/blobs/{hash}"))
            .arg("--header")
            .arg(format!("@{}", h.display()))
            .args(["--header", "X-Personal-Hub-Sync-Protocol: 15", "--header"])
            .arg(format!("X-Personal-Hub-Generation: {generation}"))
            .arg("--output")
            .arg(output.path())
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "large MIME download through verified TLS failed"
        );
        assert_eq!(super::hash(&fs::read(output.path()).unwrap()), hash);
    }
    pub(super) fn status(&self) -> Value {
        rss(self.child.id())
    }
}
impl Drop for Proxy {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = Command::new("kill")
                .args(["-TERM", &self.child.id().to_string()])
                .status();
            let _ = self.child.wait();
        }
    }
}
