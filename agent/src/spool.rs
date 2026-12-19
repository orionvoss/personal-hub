//! Bounded offline spool for unsent agent report items.
//! Writes to disk ONLY on report failure or shutdown with unsent items (zero steady-state disk churn).

use probe_core::ReportItem;
use std::{
    collections::VecDeque,
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

const MAX_ITEMS: usize = 256;
const MAX_BYTES: usize = 2 * 1024 * 1024;

pub struct ReportSpool {
    path: PathBuf,
    items: VecDeque<ReportItem>,
    dirty: bool,
}

impl ReportSpool {
    pub fn load(path: PathBuf) -> Self {
        let items = match fs::read_to_string(&path) {
            Ok(raw) => serde_json::from_str::<Vec<ReportItem>>(&raw)
                .map(|mut v| {
                    v.sort_by_key(|i| i.ts);
                    v.into_iter().collect()
                })
                .unwrap_or_default(),
            Err(_) => VecDeque::new(),
        };
        Self {
            path,
            items,
            dirty: false,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn push(&mut self, item: ReportItem) {
        self.items.push_back(item);
        while self.items.len() > MAX_ITEMS {
            self.drop_lowest_priority();
        }
        self.dirty = true;
    }

    pub fn push_front_batch(&mut self, batch: Vec<ReportItem>) {
        for item in batch.into_iter().rev() {
            self.items.push_front(item);
        }
        while self.items.len() > MAX_ITEMS {
            self.drop_lowest_priority();
        }
        self.dirty = true;
    }

    pub fn take_batch(&mut self, limit: usize) -> Vec<ReportItem> {
        let n = limit.min(self.items.len());
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            if let Some(item) = self.items.pop_front() {
                out.push(item);
            }
        }
        if n > 0 {
            self.dirty = true;
        }
        out
    }

    fn drop_lowest_priority(&mut self) {
        // Prefer keeping items containing task updates, static info, or net quality/service results.
        if let Some(idx) = self.items.iter().position(|i| {
            i.task_update.is_none()
                && i.speedtest_result.is_none()
                && i.static_info.is_none()
                && i.net_quality_round.is_none()
                && i.service_checks.is_none()
        }) {
            self.items.remove(idx);
        } else {
            self.items.pop_front();
        }
    }

    pub fn persist_if_dirty(&mut self) -> Result<(), String> {
        if !self.dirty {
            return Ok(());
        }
        if self.items.is_empty() {
            if self.path.exists() {
                let _ = fs::remove_file(&self.path);
            }
            self.dirty = false;
            return Ok(());
        }
        let mut bytes =
            serde_json::to_vec(&self.items).map_err(|e| format!("cannot encode spool: {e}"))?;
        while bytes.len() > MAX_BYTES && !self.items.is_empty() {
            self.drop_lowest_priority();
            bytes =
                serde_json::to_vec(&self.items).map_err(|e| format!("cannot encode spool: {e}"))?;
        }
        let parent = self.path.parent().unwrap_or_else(|| Path::new("."));
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("cannot create spool dir: {e}"))?;
        }
        let tmp = parent.join(format!(
            ".spool.tmp.{}",
            probe_core::random_hex(6).unwrap_or_else(|_| "0".to_owned())
        ));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)
            .map_err(|e| format!("cannot open spool tmp: {e}"))?;
        file.write_all(&bytes)
            .and_then(|()| file.sync_all())
            .map_err(|e| {
                let _ = fs::remove_file(&tmp);
                format!("cannot write spool tmp: {e}")
            })?;
        drop(file);
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
        fs::rename(&tmp, &self.path).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("cannot publish spool: {e}")
        })?;
        self.dirty = false;
        Ok(())
    }
}
