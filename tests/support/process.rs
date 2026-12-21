//! Private directories, mock credentials and owned server processes.
use super::*;

pub(crate) struct Fixture {
    pub(crate) directory: TempDir,
    pub(crate) db: PathBuf,
    pub(crate) generations: Mutex<HashMap<PathBuf, String>>,
}

impl Fixture {
    pub(crate) fn new() -> Self {
        let directory = tempfile::Builder::new()
            .prefix("personal-hub-sync-check-")
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let db = directory.path().join("sync fixture.sqlite3");
        Self {
            directory,
            db,
            generations: Mutex::new(HashMap::new()),
        }
    }

    pub(crate) fn command(&self) -> Command {
        let mut command = Command::new(BINARY);
        command
            .current_dir(self.directory.path())
            .env("PERSONAL_HUB_DB_PATH", &self.db)
            .env("PERSONAL_HUB_BIND", "127.0.0.1:0")
            .env("PERSONAL_HUB_PROBE_DISABLE_AUTO", "1");
        command
    }

    pub(crate) fn admin(&self, arguments: &[&str]) -> Output {
        self.command().args(arguments).output().unwrap()
    }

    pub(crate) fn revoke_session(&self, id: &str) -> bool {
        self.connection()
            .execute(
                "UPDATE owner_sessions SET revoked=1 WHERE receipt_namespace=?1",
                [id],
            )
            .unwrap()
            > 0
    }

    pub(crate) fn add(&self, id: &str) -> PathBuf {
        let path = self.directory.path().join(format!("{id}.header"));
        // Mock access sessions are generated only inside this shared private fixture.
        // Real key exchange and CLI generation have separate acceptance cases.
        let needs_init = !self.db.exists()
            || Connection::open(&self.db)
                .ok()
                .and_then(|c| {
                    c.query_row(
                        "SELECT count(*) FROM sqlite_schema WHERE type='table' AND name='owner_access'",
                        [],
                        |r| r.get::<_, i64>(0),
                    )
                    .ok()
                })
                .unwrap_or(0)
                == 0;
        let token = format!("phub2.{id}.{}", random_hex());
        if needs_init {
            let output = self.admin(&["owner", "status"]);
            assert!(
                output.status.success(),
                "fixture schema initialization failed"
            );
            assert!(!String::from_utf8_lossy(&output.stdout).contains(&token));
            assert!(!String::from_utf8_lossy(&output.stderr).contains(&token));
        }
        let c = self.connection();
        c.execute(
            "INSERT OR IGNORE INTO owner_access(singleton,verifier,epoch) VALUES(1,zeroblob(32),1)",
            [],
        )
        .unwrap();
        c.execute("INSERT INTO receipt_namespaces(id) VALUES(?1)", [id])
            .unwrap();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        c.execute("INSERT INTO owner_sessions(token_hash,receipt_namespace,epoch,program,csrf,created_at,last_seen,expires_at) SELECT ?1,?2,epoch,1,?3,?4,?4,?5 FROM owner_access WHERE singleton=1",rusqlite::params![Sha256::digest(token.as_bytes()).as_slice(),id,random_hex(),now,now+7776000]).unwrap();
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .unwrap();
        writeln!(file, "Authorization: Bearer {token}").unwrap();
        path
    }

    pub(crate) fn generation(&self) -> String {
        self.connection()
            .query_row(
                "SELECT generation FROM database_state WHERE singleton=1",
                [],
                |row| row.get(0),
            )
            .unwrap()
    }

    pub(crate) fn connection(&self) -> Connection {
        let connection = Connection::open(&self.db).unwrap();
        connection.busy_timeout(Duration::from_secs(5)).unwrap();
        connection
    }

    pub(crate) fn count(&self, sql: &str) -> i64 {
        self.connection()
            .query_row(sql, [], |row| row.get(0))
            .unwrap()
    }

    pub(crate) fn rows(&self, sql: &str) -> Vec<String> {
        sql_rows(&self.connection(), sql)
    }

    pub(crate) fn snapshot(&self) -> Vec<Vec<String>> {
        sql_snapshot(
            &self.connection(),
            &[
                "SELECT json_array(id, version, deleted, data) FROM time_projects ORDER BY id",
                "SELECT json_array(sequence, project_id, version, deleted, project_data, receipt_namespace, entity_type, todo_id, title, completed, event_id, event_data, series_id, series_data, deadline, plan) FROM object_changes ORDER BY sequence",
                "SELECT json_array(receipt_namespace, request_id, request_json, response_status, response_json) FROM project_requests ORDER BY receipt_namespace, request_id",
                "SELECT json_array(receipt_namespace, revoked, length(token_hash)) FROM owner_sessions ORDER BY receipt_namespace,session_id",
                "SELECT json_array(name, seq) FROM sqlite_sequence ORDER BY name",
                "SELECT json_array(generation, restored_from_generation, restored_from_backup, restored_at_utc, restored_through) FROM database_state",
                "SELECT json_array(id,version,deleted,data) FROM events ORDER BY id",
                "SELECT json_array(id,version,deleted,data) FROM calendar_series ORDER BY id",
                "SELECT json_array(receipt_namespace,request_id,request_json,response_status,response_json) FROM series_requests ORDER BY receipt_namespace,request_id",
                "SELECT json_array(receipt_namespace,request_id,request_json,response_status,response_json) FROM event_requests ORDER BY receipt_namespace,request_id",
                "SELECT json_array(id,version,deleted,title,completed,deadline,plan) FROM todos ORDER BY id",
                "SELECT json_array(receipt_namespace,request_id,request_json,response_status,response_json) FROM todo_requests ORDER BY receipt_namespace,request_id",
            ],
        )
    }

    pub(crate) fn header(&self, name: &str, contents: &str) -> PathBuf {
        let path = self.directory.path().join(name);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .unwrap();
        file.write_all(contents.as_bytes()).unwrap();
        path
    }

    pub(crate) fn assert_no_credentials_in_logs(&self, log: &Path, headers: &[&Path]) {
        let log = fs::read_to_string(log).unwrap();
        for path in headers {
            let header = fs::read_to_string(path).unwrap();
            let token = header
                .trim()
                .strip_prefix("Authorization: Bearer ")
                .unwrap();
            assert!(
                !log.contains(token),
                "a credential appeared in the server log"
            );
        }
    }
}

pub(crate) fn random_hex() -> String {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).unwrap();
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) struct Server {
    pub(crate) child: Option<Child>,
    pub(crate) address: String,
    pub(crate) log: PathBuf,
    pub(crate) pid: u32,
    pub(crate) database: PathBuf,
}

impl Server {
    pub(crate) fn start(fixture: &Fixture) -> Self {
        Self::start_command(fixture, fixture.command())
    }

    pub(crate) fn start_command(fixture: &Fixture, mut command: Command) -> Self {
        let cwd = command.get_current_dir().unwrap().to_owned();
        let database = command
            .get_envs()
            .find(|(key, _)| *key == "PERSONAL_HUB_DB_PATH")
            .and_then(|(_, value)| value)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("data/personal-hub.sqlite3"));
        let database = if database.is_absolute() {
            database
        } else {
            cwd.join(database)
        };
        let log_file = NamedTempFile::new_in(fixture.directory.path()).unwrap();
        let (_, log) = log_file.keep().unwrap();
        let child = command
            .stdout(Stdio::null())
            .stderr(File::create(&log).unwrap())
            .spawn()
            .unwrap();
        let pid = child.id();
        let mut server = Self {
            child: Some(child),
            address: String::new(),
            log,
            pid,
            database,
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            assert!(
                server.child.as_mut().unwrap().try_wait().unwrap().is_none(),
                "server exited before readiness"
            );
            let output = fs::read_to_string(&server.log).unwrap();
            if let Some(line) = output
                .lines()
                .find(|line| line.contains("HTTP server listening address="))
            {
                server.address = line.split("address=").nth(1).unwrap().trim().to_owned();
                return server;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("server startup timed out");
    }

    fn owns_process(&self) -> bool {
        owns_process(self.pid, &self.database)
    }

    pub(crate) fn stop(&mut self) {
        assert!(
            self.owns_process(),
            "test process executable/database identity mismatch"
        );
        let child = self.child.as_mut().unwrap();
        assert!(
            Command::new("kill")
                .args(["-INT", &child.id().to_string()])
                .status()
                .unwrap()
                .success()
        );
        let deadline = Instant::now() + Duration::from_secs(6);
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                assert!(
                    status.success(),
                    "SIGINT must exit successfully: {status}; {}",
                    fs::read_to_string(&self.log).unwrap()
                );
                break;
            }
            assert!(Instant::now() < deadline, "server shutdown timed out");
            thread::sleep(Duration::from_millis(5));
        }
        self.child.take();
        let log = fs::read_to_string(&self.log).unwrap();
        assert!(log.contains("Ctrl+C received; shutting down"));
        assert!(log.contains("Personal Hub stopped"));
    }
}

pub(crate) fn owns_process(pid: u32, expected_database: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let proc = PathBuf::from(format!("/proc/{pid}"));
    let executable_matches = fs::read_link(proc.join("exe")).ok() == fs::canonicalize(BINARY).ok();
    let Ok(environment) = fs::read(proc.join("environ")) else {
        return false;
    };
    let configured = environment
        .split(|byte| *byte == 0)
        .find_map(|entry| entry.strip_prefix(b"PERSONAL_HUB_DB_PATH="));
    let path = configured
        .map(|value| PathBuf::from(std::ffi::OsStr::from_bytes(value)))
        .unwrap_or_else(|| PathBuf::from("data/personal-hub.sqlite3"));
    let database = if path.is_absolute() {
        Some(path)
    } else {
        fs::read_link(proc.join("cwd"))
            .ok()
            .map(|cwd| cwd.join(path))
    };
    executable_matches && database.as_deref() == Some(expected_database)
}

impl Drop for Server {
    fn drop(&mut self) {
        let owned = self.child.is_some() && self.owns_process();
        if let Some(child) = self.child.as_mut().filter(|_| owned) {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
