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

    fn github_control(&self, assets: &Path, arguments: &[&str]) -> Output {
        let path = std::env::var_os("PATH").unwrap();
        let path = std::env::join_paths(
            std::iter::once(assets.to_path_buf()).chain(std::env::split_paths(&path)),
        )
        .unwrap();
        let output = Command::new(&self.ctl)
            .args(arguments)
            .env("PATH", path)
            .env("PHUB_TEST_RELEASE_ASSETS", assets)
            .output()
            .unwrap();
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
            .filter(|line| line.starts_with("phubk2_"))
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
        c.query_row("SELECT generation FROM database_state", [], |r| r.get(0))
            .unwrap(),
    )
}

fn github_release_fixture(directory: &Path) -> (PathBuf, Vec<u8>) {
    let assets = directory.join("release-assets");
    fs::create_dir(&assets).unwrap();
    let archive = "personal-hub-install-two.tar.gz";
    let output = Command::new("bash")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/package-release.sh"))
        .args(["--binary", BINARY, "--version", "install-two", "--output"])
        .arg(assets.join(archive))
        .output()
        .unwrap();
    successful(&output, "prepare GitHub release package");
    let checksum = Command::new("sha256sum")
        .current_dir(&assets)
        .arg(archive)
        .output()
        .unwrap();
    successful(&checksum, "hash GitHub release package");
    let curl = assets.join("curl");
    fs::write(
        &curl,
        r#"#!/usr/bin/env bash
set -euo pipefail
base=https://github.com/orionvoss/personal-hub/releases
case "${!#}" in
    "$base/latest/download/personal-hub-linux-x86_64.sha256"|"$base/download/install-two/personal-hub-linux-x86_64.sha256")
        cat -- "$PHUB_TEST_RELEASE_ASSETS/personal-hub-linux-x86_64.sha256" ;;
    "$base/download/install-two/personal-hub-install-two.tar.gz")
        while [[ $1 != --output ]]; do shift; done
        cp -- "$PHUB_TEST_RELEASE_ASSETS/personal-hub-install-two.tar.gz" "$2" ;;
    *) exit 1 ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&curl, fs::Permissions::from_mode(0o700)).unwrap();
    (assets, checksum.stdout)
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
    let invite = install.control(&["entry", "invite"]);
    successful(&invite, "issue invitation while running");
    assert!(
        String::from_utf8_lossy(&invite.stdout).starts_with(&format!("http://{address}/invite#"))
    );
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
        Some(&json!({"auth_key":auth_key(&key),"program":true})),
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
    let restored_entries: i64 = Connection::open(restored.join("database.sqlite3"))
        .unwrap()
        .query_row("SELECT count(*) FROM browser_entries", [], |r| r.get(0))
        .unwrap();
    assert_eq!(restored_entries, 0);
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
    let (assets, checksum) = github_release_fixture(f.directory.path());
    let manifest = assets.join("personal-hub-linux-x86_64.sha256");
    fs::write(&manifest, &checksum).unwrap();
    let available = install.github_control(&assets, &["check-update"]);
    successful(&available, "check GitHub release while running");
    assert!(
        String::from_utf8_lossy(&available.stdout)
            .contains("github_release=install-two\nupdate=available")
    );
    successful(&install.control(&["stop"]), "pre-upgrade stop");
    fs::write(
        &manifest,
        format!("{}  personal-hub-install-two.tar.gz\n", "0".repeat(64)),
    )
    .unwrap();
    let rejected = install.github_control(&assets, &["upgrade-github"]);
    assert!(!rejected.status.success());
    let rejection_message = String::from_utf8_lossy(&rejected.stderr);
    assert!(
        rejection_message.contains("archive checksum mismatch"),
        "unexpected rejection: {rejection_message}"
    );
    assert_eq!(
        fs::read_link(install.prefix.join("current")).unwrap(),
        old_release
    );
    assert!(!install.prefix.join("run/upgrade-blocked").exists());
    fs::write(&manifest, &checksum).unwrap();
    successful(
        &install.github_control(&assets, &["upgrade-github", "install-two"]),
        "verified GitHub release upgrade",
    );
    successful(&install.control(&["entry", "list"]), "upgraded controller");
    assert!(
        install
            .prefix
            .join("current/scripts/update-personal-hub")
            .is_file(),
        "upgraded release must include the systemd update command"
    );
    let repeated = install.github_control(&assets, &["upgrade-github"]);
    successful(&repeated, "same GitHub release is a no-op");
    assert!(String::from_utf8_lossy(&repeated.stdout).contains("update=up_to_date"));
    let run_entries = fs::read_dir(install.prefix.join("run")).unwrap();
    assert!(run_entries.into_iter().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".github-release.")
    }));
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

#[test]
fn scheduled_backups_rotate_only_verified_owned_snapshots() {
    let install = Installation::new();
    successful(&install.install("scheduled", false), "install");
    let f = install.fixture();
    assert!(!install.control(&["inspect"]).status.success());
    assert!(!f.db.exists());
    install.owner_init();
    let before = f.count("SELECT count(*) FROM owner_sessions");
    let inspect = install.control(&["inspect"]);
    successful(&inspect, "inspect without providers");
    assert!(String::from_utf8_lossy(&inspect.stdout).contains("inbound_configured=false"));
    assert_eq!(f.count("SELECT count(*) FROM owner_sessions"), before);
    successful(&install.control(&["storage"]), "storage");
    let manual = install.prefix.join("backups/manual-test");
    let upgrade = install.prefix.join("backups/pre-upgrade-test");
    for dest in [&manual, &upgrade] {
        successful(
            &install.control(&["backup", dest.to_str().unwrap()]),
            "other backup",
        );
    }
    let mut server = Server::start(f);
    let probe_path = install.prefix.join("data/probe.sqlite3");
    rusqlite::Connection::open(&probe_path)
        .unwrap()
        .execute("INSERT INTO probe_meta VALUES('backup-test','persist')", [])
        .unwrap();
    let root = install.prefix.join("backups/automatic");
    let snapshots = || {
        let mut paths: Vec<_> = fs::read_dir(&root)
            .unwrap()
            .map(|r| r.unwrap().path())
            .filter(|p| p.is_dir() && !p.is_symlink())
            .collect();
        paths.sort();
        paths
    };
    successful(
        &install.control(&["auto-backup", "2"]),
        "first automatic backup",
    );
    let first = snapshots().pop().unwrap();
    let link = root.join("auto-20000101T000000000000000Z-1");
    std::os::unix::fs::symlink(&manual, &link).unwrap();
    successful(
        &install.control(&["auto-backup", "2"]),
        "second automatic backup",
    );
    let prior = snapshots();
    assert_eq!(prior.len(), 2);
    f.connection()
        .execute_batch("CREATE TABLE invalid_schema(x)")
        .unwrap();
    assert!(!install.control(&["auto-backup", "1"]).status.success());
    assert_eq!(snapshots(), prior);
    f.connection()
        .execute_batch("DROP TABLE invalid_schema")
        .unwrap();
    successful(&install.control(&["auto-backup", "2"]), "rotate");
    assert!(!first.exists());
    assert!(!first.with_extension("probe.sqlite3").exists());
    assert_eq!(snapshots().len(), 2);
    assert!(link.is_symlink());
    let latest = snapshots().pop().unwrap();
    let restored = install.prefix.join("restores/automatic-test");
    successful(
        &install.control(&[
            "restore",
            latest.to_str().unwrap(),
            restored.to_str().unwrap(),
        ]),
        "restore automatic backup",
    );
    assert!(restored.join("database.sqlite3").is_file());
    let output = restored.join("probe.sqlite3");
    successful(
        &install.control(&[
            "probe-restore",
            latest.with_extension("probe.sqlite3").to_str().unwrap(),
            output.to_str().unwrap(),
        ]),
        "restore scheduled probe",
    );
    assert_eq!(
        rusqlite::Connection::open(output)
            .unwrap()
            .query_row(
                "SELECT value FROM probe_meta WHERE key='backup-test'",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
        "persist"
    );
    server.stop();
    for dest in [&manual, &upgrade] {
        successful(
            &install.control(&["check", dest.to_str().unwrap()]),
            "protected backup",
        );
    }
    successful(&install.control(&["diagnose"]), "snapshot metadata");
    let probe = install.prefix.join("data/probe.sqlite3");
    fs::write(&probe, b"invalid").unwrap();
    let prior = snapshots();
    assert!(!install.control(&["auto-backup", "1"]).status.success());
    assert_eq!(snapshots(), prior);
    assert!(!install.control(&["inspect"]).status.success());
    successful(&install.control(&["storage"]), "independent main database");
}
