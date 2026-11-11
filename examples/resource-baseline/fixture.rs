use crate::{Result, options::Options};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::Read,
    net::SocketAddr,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use tempfile::TempDir;

pub struct Fixture {
    directory: Option<TempDir>,
    child: Option<Child>,
    pub origin: String,
    pub key: String,
    pub startup_ms: f64,
    pub pid: u32,
}

fn environment(command: &mut Command, directory: &Path) {
    command
        .env_clear()
        .env("PATH", env::var_os("PATH").unwrap_or_default())
        .env("PERSONAL_HUB_DB_PATH", directory.join("synthetic.sqlite3"))
        .env("PERSONAL_HUB_BIND", "127.0.0.1:0")
        .current_dir(directory)
        .stdin(Stdio::null());
}

impl Fixture {
    pub async fn start(options: &Options, client: &reqwest::Client) -> Result<Self> {
        let directory = tempfile::Builder::new()
            .prefix("personal-hub-resource-")
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .map_err(|_| "temporary_directory_failed")?;
        let mut init = Command::new("script");
        environment(&mut init, directory.path());
        let output = init
            .args([
                "-qec",
                "exec \"$PHUB_PROBE_BINARY\" owner init",
                "/dev/null",
            ])
            .env("PHUB_PROBE_BINARY", &options.binary)
            .output()
            .map_err(|_| "owner_terminal_failed")?;
        if !output.status.success() {
            return Err("owner_initialization_failed");
        }
        let stdout = String::from_utf8(output.stdout).map_err(|_| "owner_output_invalid")?;
        let keys: Vec<_> = stdout
            .lines()
            .filter(|line| line.starts_with("phubk1_"))
            .collect();
        if keys.len() != 1 || keys[0].len() != 71 {
            return Err("owner_key_missing");
        }
        let key = keys[0].to_owned();
        let log = directory.path().join("server.log");
        let mut command = if let Some(cpu) = options.cpu {
            let mut command = Command::new("taskset");
            command
                .args(["--cpu-list", &cpu.to_string()])
                .arg(&options.binary);
            command
        } else {
            Command::new(&options.binary)
        };
        environment(&mut command, directory.path());
        command.stdout(Stdio::null()).stderr(
            OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(&log)
                .map_err(|_| "log_create_failed")?,
        );
        let start = Instant::now();
        let child = command.spawn().map_err(|_| "server_spawn_failed")?;
        let pid = child.id();
        let mut fixture = Self {
            directory: Some(directory),
            child: Some(child),
            origin: String::new(),
            key,
            startup_ms: 0.0,
            pid,
        };
        while start.elapsed() < Duration::from_secs(20) {
            if fixture
                .child
                .as_mut()
                .unwrap()
                .try_wait()
                .map_err(|_| "server_wait_failed")?
                .is_some()
            {
                return Err("server_exited_early");
            }
            let text = fs::read_to_string(&log).map_err(|_| "server_log_unavailable")?;
            if let Some(address) = text
                .lines()
                .find(|l| l.contains("HTTP server listening address="))
                .and_then(|l| l.split("address=").nth(1))
            {
                let address: SocketAddr = address
                    .trim()
                    .parse()
                    .map_err(|_| "invalid_server_address")?;
                if !address.ip().is_loopback() || address.port() == 0 {
                    return Err("nonlocal_server_address");
                }
                fixture.origin = format!("http://{address}");
                if client
                    .get(format!("{}/health", fixture.origin))
                    .send()
                    .await
                    .is_ok_and(|r| r.status().is_success())
                {
                    fixture.startup_ms = start.elapsed().as_secs_f64() * 1000.0;
                    return Ok(fixture);
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        Err("server_startup_timeout")
    }

    pub fn path(&self) -> &Path {
        self.directory.as_ref().unwrap().path()
    }

    pub fn resources(&self) -> Result<Value> {
        let status = fs::read_to_string(format!("/proc/{}/status", self.pid))
            .map_err(|_| "server_proc_unavailable")?;
        let field = |name: &str| -> Result<u64> {
            status
                .lines()
                .find_map(|l| l.strip_prefix(name))
                .and_then(|v| v.split_whitespace().next())
                .and_then(|v| v.parse().ok())
                .ok_or("server_metric_missing")
        };
        Ok(
            json!({"vm_rss_kib":field("VmRSS:")?,"vm_hwm_kib":field("VmHWM:")?,"threads":field("Threads:")?,
            "cpus_allowed":status.lines().find_map(|l|l.strip_prefix("Cpus_allowed_list:")).unwrap_or("").trim()}),
        )
    }

    pub fn binary_identity(&self) -> Result<(u64, String)> {
        // Hash the running executable inode, even if its original path changes.
        let mut binary = File::open(format!("/proc/{}/exe", self.pid))
            .map_err(|_| "binary_identity_unavailable")?;
        let mut hash = Sha256::new();
        let mut buffer = [0u8; 64 * 1024];
        let mut size = 0u64;
        loop {
            let read = binary.read(&mut buffer).map_err(|_| "binary_hash_failed")?;
            if read == 0 {
                break;
            }
            hash.update(&buffer[..read]);
            size += read as u64;
        }
        Ok((
            size,
            hash.finalize().iter().map(|b| format!("{b:02x}")).collect(),
        ))
    }

    pub fn stop(&mut self) -> Result<()> {
        let Some(child) = self.child.as_mut() else {
            return Ok(());
        };
        if child
            .try_wait()
            .map_err(|_| "server_wait_failed")?
            .is_none()
        {
            if fs::read_link(format!("/proc/{}/cwd", child.id()))
                .map_err(|_| "server_identity_failed")?
                != self.directory.as_ref().unwrap().path()
            {
                return Err("server_identity_mismatch");
            }
            if !Command::new("kill")
                .args(["-INT", &child.id().to_string()])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map_err(|_| "server_signal_failed")?
                .success()
            {
                return Err("server_signal_failed");
            }
            let deadline = Instant::now() + Duration::from_secs(8);
            loop {
                if let Some(status) = child.try_wait().map_err(|_| "server_wait_failed")? {
                    if !status.success() {
                        return Err("server_shutdown_failed");
                    }
                    break;
                }
                if Instant::now() >= deadline {
                    return Err("server_shutdown_timeout");
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        self.child.take();
        Ok(())
    }

    pub fn remove(mut self) -> Result<()> {
        if self.child.is_some() {
            return Err("server_still_owned");
        }
        self.directory
            .take()
            .unwrap()
            .close()
            .map_err(|_| "temporary_cleanup_failed")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // Only this still-owned Child handle is killed/reaped; never search by name.
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
