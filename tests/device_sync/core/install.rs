//! One real, private installation lifecycle; no external interpreter or service.
use super::*;
use std::net::TcpListener;

struct Installation {
    fixture: Option<Fixture>,
    prefix: PathBuf,
    ctl: PathBuf,
}

impl Installation {
    fn new() -> Self {
        let mut fixture = Fixture::new();
        let prefix = fixture.directory.path().join("installed hub");
        fixture.db = prefix.join("data/personal-hub.sqlite3");
        Self {
            fixture: Some(fixture),
            ctl: prefix.join("bin/personal-hubctl"),
            prefix,
        }
    }

    fn fixture(&self) -> &Fixture {
        self.fixture.as_ref().unwrap()
    }

    fn record(&self, step: &str, output: &Output) {
        let mut log = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(self.fixture().directory.path().join("install-admin.log"))
            .unwrap();
        writeln!(log, "{step}").unwrap();
        log.write_all(&output.stdout).unwrap();
        log.write_all(&output.stderr).unwrap();
    }

    fn install(&self, version: &str, upgrade: bool) -> Output {
        let mut command = Command::new("bash");
        command
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/install.sh"))
            .arg("--prefix")
            .arg(&self.prefix)
            .arg("--binary")
            .arg(BINARY)
            .arg("--version")
            .arg(version);
        if upgrade {
            command.arg("--upgrade");
        }
        let output = command.output().unwrap();
        self.record("install", &output);
        output
    }

    fn control(&self, arguments: &[&str]) -> Output {
        let output = Command::new(&self.ctl).args(arguments).output().unwrap();
        self.record(arguments[0], &output);
        output
    }

    fn owner_init(&self) -> String {
        // Reuse the owner's PTY mechanism, targeting the installed CLI. Its
        // one-time simulated key stays in memory, never in the admin log.
        let output = Command::new("script")
            .args(["-qec", "exec \"$PHUB_INSTALL_CTL\" owner init", "/dev/null"])
            .env("PHUB_INSTALL_CTL", &self.ctl)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        successful(&output, "owner initialization");
        let text = String::from_utf8(output.stdout).unwrap();
        let keys: Vec<_> = text
            .lines()
            .map(str::trim)
            .filter(|line| line.starts_with("phubk1_"))
            .collect();
        assert_eq!(keys.len(), 1, "owner init must show exactly one key");
        assert_eq!(keys[0].len(), 71);
        assert!(!String::from_utf8_lossy(&output.stderr).contains(keys[0]));
        keys[0].to_owned()
    }
}

impl Drop for Installation {
    fn drop(&mut self) {
        // The installed controller checks PID start time, executable inode and
        // exact database before signalling. No kill-all or unverified cleanup.
        let stopped = !self.ctl.is_file()
            || Command::new(&self.ctl)
                .arg("stop")
                .output()
                .is_ok_and(|output| output.status.success());
        if (!stopped || thread::panicking())
            && let Some(fixture) = self.fixture.take()
        {
            let path = fixture.directory.keep();
            eprintln!(
                "Private synthetic installation fixture retained: {}",
                path.display()
            );
        }
    }
}

fn successful(output: &Output, step: &str) {
    assert!(
        output.status.success(),
        "installation check failed at {step}: {} (private log retained)",
        output.status
    );
}

fn snapshot_values(path: &Path) -> (String, String) {
    let c = read_snapshot(path);
    (
        c.query_row(
            "SELECT data FROM material_entries WHERE id='install-note'",
            [],
            |r| r.get(0),
        )
        .unwrap(),
        c.query_row("SELECT generation FROM sync_history", [], |r| r.get(0))
            .unwrap(),
    )
}

#[test]
fn installed_prefix_initialization_backup_restore_upgrade() {
    let install = Installation::new();
    successful(&install.install("install-one", false), "fresh installation");
    let f = install.fixture();
    let config_path = install.prefix.join("config/personal-hub.env");
    let key_path = install.prefix.join("config/mail.key");
    assert!(
        !f.db.exists() && !key_path.exists(),
        "install must not initialize data or secrets"
    );
    let diagnostic = install.control(&["diagnose"]);
    successful(&diagnostic, "read-only diagnosis");
    assert!(
        !f.db.exists(),
        "diagnose must not create/migrate the database"
    );
    successful(&install.control(&["mail-key"]), "mail key generation");
    let mail_key = fs::read(&key_path).unwrap();
    assert_eq!(mail_key.len(), 32);
    assert_eq!(
        fs::metadata(&key_path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(
        !install.control(&["mail-key"]).status.success(),
        "mail key must not be overwritten"
    );
    assert!(
        fs::read(&key_path).unwrap() == mail_key,
        "mail key changed after rejected replacement"
    );

    // This Rust test runs in Linux/WSL, so the socket uses the server's namespace.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let config = fs::read_to_string(&config_path).unwrap().replace(
        "PERSONAL_HUB_BIND=127.0.0.1:3000",
        &format!("PERSONAL_HUB_BIND={address}"),
    );
    fs::write(&config_path, config.as_bytes()).unwrap();
    drop(listener);
    let key = install.owner_init();
    successful(&install.control(&["start"]), "initial startup");
    let denied = request(f, &address, None, "GET", "/materials/entries", None);
    assert_eq!(denied.status, 401);
    let login_headers = f.header(
        "login.headers",
        &format!("X-Personal-Hub-Login: 1\nOrigin: http://{address}\n"),
    );
    let login = request(
        f,
        &address,
        Some(&login_headers),
        "POST",
        "/auth/login",
        Some(&json!({"access_key":key,"program":true})),
    );
    assert_eq!(login.status, 200, "installed service login failed");
    let token = login.body["session_token"].as_str().unwrap().to_owned();
    let header = program_header(f, &login);
    let created = request(
        f,
        &address,
        Some(&header),
        "POST",
        "/materials/commands",
        Some(&json!({
            "request_id":"install-create","material_id":"install-note","base_version":0,
            "operation":{"type":"create","kind":"note","data":{"title":"Installation fixture","collection":"Checks","tags":["synthetic"],"links":[],"content":"retained synthetic note","url":null,"file":null}}
        })),
    );
    assert_eq!(created.status, 200, "installed service mutation failed");

    let artifact = install.prefix.join("backups/fixture");
    let restored = install.prefix.join("restores/fixture");
    successful(
        &install.control(&["backup", artifact.to_str().unwrap()]),
        "live consistent backup",
    );
    successful(
        &install.control(&["check", artifact.to_str().unwrap()]),
        "backup check",
    );
    successful(
        &install.control(&[
            "restore",
            artifact.to_str().unwrap(),
            restored.to_str().unwrap(),
        ]),
        "new-path restore",
    );
    assert!(
        !install
            .control(&[
                "restore",
                artifact.to_str().unwrap(),
                restored.to_str().unwrap()
            ])
            .status
            .success(),
        "restore must not overwrite an existing directory"
    );
    let original = snapshot_values(&artifact.join("database.sqlite3"));
    let recovered = snapshot_values(&restored.join("database.sqlite3"));
    assert!(original.0 == recovered.0, "restore changed material data");
    assert_eq!(
        serde_json::from_str::<Value>(&recovered.0).unwrap()["content"],
        "retained synthetic note"
    );
    assert_ne!(
        original.1, recovered.1,
        "restore must generate a new generation"
    );

    let old_release = fs::read_link(install.prefix.join("current")).unwrap();
    assert!(
        !install.install("forbidden-live", true).status.success(),
        "upgrade must require a stopped service"
    );
    assert_eq!(
        fs::read_link(install.prefix.join("current")).unwrap(),
        old_release
    );
    successful(&install.control(&["stop"]), "pre-upgrade stop");
    successful(&install.install("install-two", true), "same-binary upgrade");
    assert_ne!(
        fs::read_link(install.prefix.join("current")).unwrap(),
        old_release
    );
    assert!(
        install.prefix.join(old_release).is_dir(),
        "upgrade removed the old version"
    );
    assert!(
        fs::read(&config_path).unwrap() == config.as_bytes(),
        "upgrade changed configuration"
    );
    assert!(
        fs::read(&key_path).unwrap() == mail_key,
        "upgrade changed the mail key"
    );
    assert!(!install.prefix.join("run/upgrade-blocked").exists());
    successful(&install.control(&["start"]), "post-upgrade restart");
    let after = request(
        f,
        &address,
        Some(&header),
        "GET",
        "/materials/entries/install-note",
        None,
    );
    assert_eq!(
        after.status, 200,
        "original session should survive ordinary upgrade"
    );
    assert!(
        after.body["material"] == created.body["material"],
        "upgrade changed the material snapshot"
    );
    for bytes in [
        fs::read(f.directory.path().join("install-admin.log")).unwrap(),
        diagnostic.stdout,
    ] {
        assert!(
            !bytes.windows(key.len()).any(|part| part == key.as_bytes()),
            "access key leaked into diagnostics"
        );
        assert!(
            !bytes
                .windows(token.len())
                .any(|part| part == token.as_bytes()),
            "session token leaked into diagnostics"
        );
        assert!(
            !bytes
                .windows(mail_key.len())
                .any(|part| part == mail_key.as_slice()),
            "mail key leaked into diagnostics"
        );
    }
    successful(&install.control(&["stop"]), "final graceful stop");
}
